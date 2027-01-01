//! Production des usines et des raffineries (A-09), arrivages des ports d'outre-mer (G-03), en logique pure : ce
//! que fait chaque site d'après le serveur, ce qu'il pourrait faire d'après le catalogue, et ce qu'on en dit.
//!
//! Un site tenu suit sa file, une tâche après l'autre, un nombre de lots chacune ou sans fin. Lot après lot, il prend ses matières aux dépôts de son emprise et y laisse ses
//! produits. Un engin neuf en sort avec un équipage pris dans la garnison, là où il y a une place pour lui.
//! Les colons des environs y travaillent d'eux-mêmes et le font aller plus vite (A-15). Le serveur en juge ; l'ordre de
//! produire ne s'adresse à aucune unité.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, Engin, EnginNeuf, IdMetier, IdRecette, IdRessource, Recette, TypeLieu};
use beta1_common::geo::Pos;
use beta1_common::lieux::Lieu;
use beta1_common::protocol::{Consigne, EtatProduction, GesteFile, ProductionVue, Sorte, TICKS_PER_SECOND, TacheVue};

use crate::cargaison::Chose;
use crate::nombres::duree;
use crate::textes::Textes;

/// Un site : sa catégorie de lieux, son rang dans celle-ci.
pub type Cle = (u8, u32);

/// Ce que fait chaque site, d'après le serveur.
pub type Productions = BTreeMap<Cle, ProductionVue>;

/// Nom de ce que fait une recette : « Obus explosifs de 155 mm ».
pub fn nom(c: &Catalogue, t: &Textes, recette: u16) -> String {
    c.recettes().get(usize::from(recette)).map_or_else(String::new, |r| t.texte(&format!("recette-{}", r.id)))
}

/// Des quantités à la suite : « 2 000 kg d'acier, 400 kg d'explosifs ».
pub fn lots(l: &[(IdRessource, f32)], c: &Catalogue, t: &Textes) -> String {
    let mots: Vec<String> = l.iter().map(|&(r, q)| t.compte(c, r, q)).collect();
    mots.join(", ")
}

/// Un engin que monte une recette, et son équipage : « 1 Griffon, avec un équipage de 2 ».
fn engin(e: &EnginNeuf, c: &Catalogue, t: &Textes) -> String {
    let nom = match e.quoi {
        Engin::Unite(x) => t.nom_unite(c, x.0),
        Engin::Aeronef(x) => t.nom_aeronef(c, x.0),
        Engin::Navire(x) => t.nom_navire(c, x.0),
    };
    format!("1 {nom}, avec un équipage de {}", e.equipage)
}

/// L'engin que donne un lot, ou sa première ressource.
fn produit(r: &Recette) -> Option<Chose> {
    let engin = r.engin.map(|e| match e.quoi {
        Engin::Unite(x) => Chose::Type(Sorte::Unite, x.0),
        Engin::Aeronef(x) => Chose::Type(Sorte::Aeronef, x.0),
        Engin::Navire(x) => Chose::Type(Sorte::Navire, x.0),
    });
    engin.or_else(|| r.produits.first().map(|p| Chose::Ressource(p.0.0)))
}

/// Ce que prend un lot, ce qu'il donne, et en combien de temps.
fn detail(r: &Recette, c: &Catalogue, t: &Textes) -> String {
    let produits = (!r.produits.is_empty()).then(|| lots(&r.produits, c, t));
    let rendu: Vec<String> = r.engin.map(|e| engin(&e, c, t)).into_iter().chain(produits).collect();
    format!("{} donnent {} · {}", lots(&r.intrants, c, t), rendu.join(", "), duree(r.duree))
}

/// Ce qu'attend l'engin fini de ce site : un équipage, ou une place à sa taille.
fn attente(v: &ProductionVue, c: &Catalogue) -> String {
    let Some(e) = en_cours(v).and_then(|x| c.recette(IdRecette(x.recette))?.engin) else { return "fini".to_owned() };
    if v.etat == EtatProduction::SansEquipage {
        return format!("fini, attend un équipage de {} personnes", e.equipage);
    }
    let place = match e.quoi {
        Engin::Unite(_) => "de la place pour sortir",
        Engin::Aeronef(x) if c.aeronef(x).is_some_and(|a| a.voilure_fixe.is_some()) => {
            "un emplacement libre à sa taille"
        }
        Engin::Aeronef(_) => "une case dégagée devant l'usine",
        Engin::Navire(_) => "un mouillage libre",
    };
    format!("fini, attend {place}")
}

/// La tâche en tête de la file : celle qu'il fait.
fn en_cours(v: &ProductionVue) -> Option<TacheVue> {
    v.file.first().copied()
}

/// Part faite du lot en cours, dans [0, 1].
pub fn part(v: &ProductionVue) -> f32 {
    f32::from(en_cours(v).map_or(0, |x| x.avancement)) / f32::from(u8::MAX)
}

/// Ce qui arrête un lot en cours, en deux mots ; `None` : il avance, ou le site n'est pas tenu.
pub fn arret(v: &ProductionVue) -> Option<&'static str> {
    match v.etat {
        EtatProduction::Manque(_) => Some("attend ses matières"),
        EtatProduction::SansCourant => Some("sans courant"),
        EtatProduction::SansEquipage => Some("fini, attend un équipage"),
        EtatProduction::SansPlace => Some("fini, attend une place"),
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
        EtatProduction::SansEquipage | EtatProduction::SansPlace => attente(v, c),
    };
    let faits = match v.lots {
        0 => String::new(),
        1 => " · 1 lot fait".to_owned(),
        n => format!(" · {n} lots faits"),
    };
    let apres = match v.file.len() {
        0 | 1 => String::new(),
        n => format!(" · {} à suivre", n - 1),
    };
    format!("{} : {etat}{faits}{apres}", en_cours(v).map_or_else(String::new, |x| nom(c, t, x.recette)))
}

/// Un métier, en minuscules, pour une phrase : « soudeur ».
pub fn metier(c: &Catalogue, t: &Textes, id: IdMetier) -> String {
    c.metier(id).map_or_else(String::new, |m| t.texte(&format!("metier-{}", m.id)).to_lowercase())
}

/// Les colons qui travaillent dans un site de type `genre` : « 240 colons au travail sur 300 postes, dont 31 du
/// métier (chimiste) » ; vide : il n'offre pas d'emploi.
fn equipe(v: &ProductionVue, genre: &TypeLieu, c: &Catalogue, t: &Textes) -> String {
    let Some(e) = genre.emploi else { return String::new() };
    let metier = metier(c, t, e.metier);
    if v.ouvriers == 0 {
        return format!("aucun colon n'y travaille : {} postes ({metier})", e.postes);
    }
    let ouvriers = crate::colons::en_mots(v.ouvriers);
    format!("{ouvriers} au travail sur {} postes, dont {} du métier ({metier})", e.postes, v.qualifies)
}

/// Dans combien de temps arrive le prochain arrivage d'un port d'outre-mer : le premier est au début de la partie.
pub fn prochain_arrivage(genre: &TypeLieu, tick: u64) -> Option<String> {
    let periode = f64::from(genre.arrivages.as_ref()?.periode);
    let reste = (periode - (tick as f64 / f64::from(TICKS_PER_SECOND)) % periode) as f32;
    Some(format!("prochain arrivage dans {}", duree(reste)))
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
    /// L'engin, ou la ressource, qu'il donne d'abord.
    pub produit: Option<Chose>,
}

/// Une tâche de la file, en mots.
#[derive(Debug, Clone, PartialEq)]
pub struct Tache {
    pub recette: u16,
    pub nom: String,
    /// Ce qu'il en reste : « 12 lots », « sans fin ».
    pub lots: String,
    /// Elle n'a pas de fin : rien ne passe après elle.
    pub sans_fin: bool,
    pub produit: Option<Chose>,
}

/// Ce qui reste d'une tâche, en mots.
fn restants(lots: u16) -> String {
    match lots {
        0 => "sans fin".to_owned(),
        1 => "1 lot".to_owned(),
        n => format!("{n} lots"),
    }
}

/// Un site tenu, tel que le montrent le menu Production et sa fenêtre.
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
    /// Les colons qui y travaillent, en mots ; vide : il ne produit rien, ou n'en emploie pas.
    pub equipe: String,
    /// Sa file, la tâche en cours d'abord.
    pub file: Vec<Tache>,
    /// Ce qu'il sait faire, par ordre alphabétique.
    pub choix: Vec<Choix>,
}

impl Site {
    /// Le site `cle` qu'est le lieu `l`, de type `genre`.
    pub fn new(cle: Cle, l: &Lieu, genre: &TypeLieu, vue: Option<&ProductionVue>, c: &Catalogue, t: &Textes) -> Site {
        let choix = genre.recettes.iter().filter_map(|&k| {
            let r = c.recette(k)?;
            Some(Choix { recette: k.0, nom: nom(c, t, k.0), detail: detail(r, c, t), produit: produit(r) })
        });
        let mut choix: Vec<Choix> = choix.collect();
        choix.sort_by(|a, b| a.nom.cmp(&b.nom));
        let tache = |x: &TacheVue| Tache {
            recette: x.recette,
            nom: nom(c, t, x.recette),
            lots: restants(x.lots),
            sans_fin: x.lots == 0,
            produit: c.recette(IdRecette(x.recette)).and_then(produit),
        };
        let sorte = t.texte(&format!("lieu-{}", genre.id));
        Site {
            cle,
            pos: l.pos,
            nom: match l.nom.as_str() {
                "" => sorte,
                // « Raffinerie des Antilles » dit déjà ce qu'elle est.
                nom if nom.starts_with(&sorte) => nom.to_owned(),
                nom => format!("{nom} · {sorte}"),
            },
            vue: vue.cloned(),
            etat: vue.map_or_else(|| "Ne produit rien".to_owned(), |v| phrase(v, c, t)),
            equipe: vue.map_or_else(String::new, |v| equipe(v, genre, c, t)),
            file: vue.map_or_else(Vec::new, |v| v.file.iter().map(tache).collect()),
            choix,
        }
    }
}

/// L'ordre : la file du site `cle` change ainsi.
pub fn ordre((categorie, rang): Cle, geste: GesteFile) -> (Vec<u32>, Consigne) {
    (Vec::new(), Consigne::Produire { categorie, rang, geste })
}

#[cfg(test)]
pub(crate) mod tests {
    use beta1_common::catalogue::{Arrivages, Emploi, Metier, TypeRessource};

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
            engin: None,
            duree: 3_600.0,
        };
        x.recettes = vec![recette("aller", 0, 1), recette("retour", 1, 0)];
        let usine = TypeLieu { recettes: vec![IdRecette(0), IdRecette(1)], ..genre("usine", "armement", &[], 10) };
        let arrivages = Some(Arrivages { periode: 14.0 * 86_400.0, stocks: vec![(IdRessource(0), 500.0)] });
        // Triés par identifiant, comme le catalogue les range.
        x.lieux = vec![TypeLieu { arrivages, ..genre("port", "ports", &[], 100) }, usine];
        Catalogue::new(x).unwrap()
    }

    fn vue(etat: EtatProduction, avancement: u8, lots: u32) -> ProductionVue {
        let file = vec![TacheVue { recette: 0, lots: 0, avancement }];
        ProductionVue { categorie: 11, rang: 0, etat, file, lots, ouvriers: 0, qualifies: 0 }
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
        let dit = Lieu { nom: "lieu-usine de Tarbes".to_owned(), ..l.clone() };
        assert_eq!(Site::new((11, 0), &dit, genre, None, &c, &t).nom, "lieu-usine de Tarbes");
        let noms: Vec<&str> = s.choix.iter().map(|x| x.nom.as_str()).collect();
        assert_eq!(noms, ["recette-aller", "recette-retour"]);
        let (brut, fini) = (t.compte(&c, IdRessource(0), 60.0), t.compte(&c, IdRessource(1), 30.0));
        assert_eq!(s.choix[0].detail, format!("{brut} donnent {fini} · ≈ 1 h 00"));
        assert!(s.file.is_empty() && s.equipe.is_empty(), "rien en file, ni emploi");
        let mut v = vue(EtatProduction::Marche, 51, 0);
        v.file.extend([(1, 12), (0, 1)].map(|(recette, lots)| TacheVue { recette, lots, avancement: 0 }));
        let s = Site::new((11, 0), &l, genre, Some(&v), &c, &t);
        let file: Vec<(&str, &str)> = s.file.iter().map(|x| (x.nom.as_str(), x.lots.as_str())).collect();
        assert_eq!(file, [("recette-aller", "sans fin"), ("recette-retour", "12 lots"), ("recette-aller", "1 lot")]);
        assert_eq!(s.etat, "recette-aller : 20 % · 2 à suivre");
    }

    #[test]
    fn un_site_dit_qui_y_travaille() {
        let mut x = contenu();
        x.metiers = vec![Metier { id: "chimiste".into(), part: 0.1 }];
        let (c, t) = (Catalogue::new(x).unwrap(), Textes::default());
        let emploi = Some(Emploi { postes: 300, metier: IdMetier(0) });
        let usine = TypeLieu { emploi, ..genre("usine", "armement", &[], 10) };
        let dire = |ouvriers, qualifies| {
            let v = ProductionVue { ouvriers, qualifies, ..vue(EtatProduction::Marche, 0, 0) };
            equipe(&v, &usine, &c, &t)
        };
        assert_eq!(dire(0, 0), "aucun colon n'y travaille : 300 postes (metier-chimiste)");
        assert_eq!(dire(240, 31), "240 colons au travail sur 300 postes, dont 31 du métier (metier-chimiste)");
    }

    /// Le même catalogue, dont la première recette monte un char.
    pub(crate) fn catalogue_d_engins() -> (Catalogue, Engin) {
        let mut x = contenu();
        let char = x.unites.iter().position(|u| u.vehicule.is_some()).unwrap() as u16;
        let quoi = Engin::Unite(beta1_common::catalogue::IdUnite(char));
        x.recettes = vec![Recette {
            id: "char".into(),
            intrants: vec![(IdRessource(0), 60.0)],
            produits: Vec::new(),
            engin: Some(EnginNeuf { quoi, equipage: 3, portee: 500.0 }),
            duree: 3_600.0,
        }];
        x.lieux = vec![TypeLieu { recettes: vec![IdRecette(0)], ..genre("usine", "armement", &[], 10) }];
        (Catalogue::new(x).unwrap(), quoi)
    }

    #[test]
    fn un_engin_neuf_attend_un_equipage_ou_une_place() {
        let ((c, quoi), t) = (catalogue_d_engins(), Textes::default());
        let Engin::Unite(char) = quoi else { panic!("un véhicule") };
        let matiere = t.compte(&c, IdRessource(0), 60.0);
        let attendu = format!("{matiere} donnent 1 {}, avec un équipage de 3 · ≈ 1 h 00", t.nom_unite(&c, char.0));
        assert_eq!(detail(&c.recettes()[0], &c, &t), attendu);
        assert_eq!(
            phrase(&vue(EtatProduction::SansEquipage, 255, 1), &c, &t),
            "recette-char : fini, attend un équipage de 3 personnes · 1 lot fait"
        );
        assert_eq!(
            phrase(&vue(EtatProduction::SansPlace, 255, 0), &c, &t),
            "recette-char : fini, attend de la place pour sortir"
        );
        assert_eq!(arret(&vue(EtatProduction::SansPlace, 255, 0)), Some("fini, attend une place"));
    }

    #[test]
    fn un_port_dit_quand_vient_le_prochain_arrivage() {
        let c = catalogue();
        let port = c.lieux().iter().find(|x| x.id == "port").unwrap();
        let apres = |heures: u64| prochain_arrivage(port, heures * 3_600 * u64::from(TICKS_PER_SECOND)).unwrap();
        assert_eq!(apres(20), "prochain arrivage dans ≈ 13 j 4 h");
        assert_eq!(apres(14 * 24 - 5), "prochain arrivage dans ≈ 5 h 00");
        assert_eq!(apres(14 * 24 + 20), "prochain arrivage dans ≈ 13 j 4 h", "de nouveau");
        assert_eq!(prochain_arrivage(&genre("port", "ports", &[], 100), 0), None);
    }

    #[test]
    fn l_ordre_ne_va_a_aucune_unite() {
        let (unites, consigne) = ordre((11, 4), GesteFile::Vider);
        assert_eq!(consigne, Consigne::Produire { categorie: 11, rang: 4, geste: GesteFile::Vider });
        assert!(unites.is_empty() && crate::state::ordre(unites, consigne).is_some());
    }
}
