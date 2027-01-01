//! Arbre de l'organigramme (D-01) : les rangées du menu **Organigramme**, et à qui s'adressent les ordres Détacher et
//! Rattacher. Logique pure, testée en natif ; le menu est dans `interface::organigramme`.
//!
//! Les formations au sommet sont rangées par commandement : sous les brigades, divisions et armées dont leur régiment
//! dépend, telles que le catalogue les décrit ; ou par lieu : à terre, les groupes navals, les patrouilles d'aéronefs,
//! puis à bord de chaque navire (G-06), les plus grandes d'abord. Un commandement range, il ne se commande pas. Un navire
//! ou un aéronef peut n'être d'aucune formation : on en fait un groupe naval ou une patrouille en les détachant ensemble.
//! Une formation encore à bord se choisit et se commande comme une autre : elle fera, une fois à terre, ce qu'on lui a dit.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use beta1_common::catalogue::{Catalogue, Commandement, Echelon, IdCommandement};
use beta1_common::protocol::{
    CONSIGNE_APPROVISIONNER, CONSIGNE_BATIR, CONSIGNE_DECONTAMINER, CONSIGNE_ENTRER, CONSIGNE_ETEINDRE,
    CONSIGNE_FORMER, CONSIGNE_FRET, CONSIGNE_NAVETTE, CONSIGNE_NAVETTE_LARGAGE, CONSIGNE_PARCOURIR,
    CONSIGNE_PATROUILLER, CONSIGNE_POSTER, CONSIGNE_RAVITAILLER, CONSIGNE_REJOINDRE, CONSIGNE_REMBARQUER,
    CONSIGNE_SECURISER, CONSIGNE_TENIR, CONSIGNE_TRAITER_CORPS, CONSIGNE_TRANSBORDER, FormationVue, MAX_UNITES_ORDRE,
};

use super::Organigramme;

/// À qui s'adresse un ordre Détacher ou Rattacher.
#[derive(Debug, Clone, PartialEq)]
pub enum Cible {
    /// La formation entière, avec ses subordonnées.
    Formation(u32),
    /// Ces unités, une par une.
    Unites(Vec<u32>),
}

/// Une sélection, et ce qu'elle a de navires et d'aéronefs.
#[derive(Debug, Clone, PartialEq)]
pub struct Choix<'a> {
    pub tous: &'a BTreeSet<u32>,
    pub navires: BTreeSet<u32>,
    pub aeronefs: BTreeSet<u32>,
}

/// Où sont les formations au sommet, dans l'ordre du menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Lieu {
    ATerre,
    EnMer,
    Aeronefs,
    /// Encore à bord de ce navire.
    ABord(u32),
}

/// Comment le menu range les formations au sommet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Rangement {
    #[default]
    ParCommandement,
    ParLieu,
    /// Les groupements tactiques des joueurs, que l'organigramme ne connaît pas ([`crate::groupements`]).
    ParGroupement,
}

/// Ce qui se déplie dans l'arbre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Noeud {
    /// Indice dans le catalogue.
    Commandement(u16),
    Formation(u32),
}

/// Ce que le joueur a fait de l'arbre.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vu {
    pub rangement: Rangement,
    /// Ce dont les subordonnées se montrent.
    pub deplies: BTreeSet<Noeud>,
    /// La sélection attend la formation où se rattacher.
    pub rattacher: bool,
}

/// Une rangée du menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Rangee {
    /// Où est ce qui suit, ou de qui.
    Lieu(String),
    Commandement(Grade),
    Formation(Ligne),
}

/// Un commandement du menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Grade {
    pub commandement: u16,
    pub nom: String,
    pub profondeur: u8,
    /// Unités de ses régiments et de ceux de ses subordonnés.
    pub effectif: u32,
    pub depliee: bool,
}

/// Une formation du menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Ligne {
    pub formation: u32,
    /// Son modèle au catalogue ; `None` : un groupe ad hoc.
    pub modele: Option<u16>,
    pub nom: String,
    /// Le navire qui la porte ; vide : à terre, ou déjà dit au-dessus.
    pub a_bord: String,
    /// Échelons au-dessus d'elle, dans l'arbre.
    pub profondeur: u8,
    /// Unités, subordonnées comprises.
    pub effectif: u32,
    /// Ses subordonnées se montrent, ou non ; `None` : elle n'en a pas.
    pub depliee: Option<bool>,
    /// Son ordre en cours ; vide : un ordre bref, ou inconnu.
    pub ordre: &'static str,
    /// Elle est toute la sélection.
    pub choisie: bool,
    /// La sélection peut s'y rattacher.
    pub accueille: bool,
}

/// Noms que prend le menu : d'une formation (vrai : le nom complet, avec son régiment), d'un navire, d'un commandement.
pub struct Noms<'a> {
    pub formation: &'a dyn Fn(u32, bool) -> String,
    pub navire: &'a dyn Fn(u32) -> String,
    pub commandement: &'a dyn Fn(&Commandement) -> String,
}

/// Commandement au-dessus d'un régiment, et ceux au-dessus de lui, du plus proche au plus haut.
pub(crate) fn superieurs(c: &Catalogue, regiment: Option<u16>) -> Vec<IdCommandement> {
    let premier = regiment.and_then(|r| c.regiments().get(usize::from(r))?.commandement);
    std::iter::successors(premier, |x| c.commandement(*x)?.parent).collect()
}

/// Nom d'un ordre qui dure, d'après le genre de sa consigne.
fn ordre(genre: u8) -> &'static str {
    match genre {
        CONSIGNE_TENIR => "Tenir",
        CONSIGNE_REJOINDRE | CONSIGNE_FORMER => "Rejoindre",
        CONSIGNE_PATROUILLER => "Patrouiller",
        CONSIGNE_PARCOURIR => "Points de passage",
        CONSIGNE_ENTRER => "Entrer",
        CONSIGNE_POSTER => "Se poster",
        CONSIGNE_BATIR => "Bâtir",
        CONSIGNE_RAVITAILLER => "Ravitailler",
        CONSIGNE_APPROVISIONNER => "Approvisionner",
        CONSIGNE_DECONTAMINER => "Décontaminer",
        CONSIGNE_TRAITER_CORPS => "Traiter les corps",
        CONSIGNE_ETEINDRE => "Éteindre le feu",
        CONSIGNE_SECURISER => "Sécuriser",
        CONSIGNE_NAVETTE | CONSIGNE_TRANSBORDER => "Navette",
        CONSIGNE_REMBARQUER => "Rembarquer",
        CONSIGNE_NAVETTE_LARGAGE => "Navette de largage",
        CONSIGNE_FRET => "Navette de fret",
        _ => "",
    }
}

impl Organigramme {
    /// Unités de `f`, subordonnées comprises, sans les énumérer.
    pub fn effectif(&self, f: u32) -> u32 {
        let (mut n, mut pile, mut vues) = (0, vec![f], BTreeSet::new());
        while let Some(x) = pile.pop().filter(|x| vues.insert(*x)) {
            n += self.formations.get(&x).map_or(0, |fx| fx.membres.len());
            pile.extend(self.subordonnees(x));
        }
        n
    }

    /// Unités parmi `choisies` dont la formation a encore du monde à bord d'un navire, et ce navire.
    pub fn embarquees(&self, choisies: &BTreeSet<u32>) -> BTreeMap<u32, u32> {
        let navire = |u: &u32| self.formations.get(&self.formation_de(*u)?)?.navire;
        choisies.iter().filter_map(|u| Some((*u, navire(u)?))).collect()
    }

    /// Ce qui, dans la sélection, peut être d'une formation : pas un train. `None` : rien, ou trop pour un ordre.
    fn rangs(&self, choix: &Choix) -> Option<Vec<u32>> {
        let seul = |u: &u32| choix.navires.contains(u) || choix.aeronefs.contains(u);
        let v: Vec<u32> = choix.tous.iter().copied().filter(|u| self.formation_de(*u).is_some() || seul(u)).collect();
        (1..=MAX_UNITES_ORDRE).contains(&v.len()).then_some(v)
    }

    /// Rien de choisi n'est encore d'une formation : le détacher, c'est en faire une.
    pub fn sans_formation(&self, choix: &Choix) -> bool {
        choix.tous.iter().all(|u| self.formation_de(*u).is_none())
    }

    /// Qui un ordre Détacher ferait passer au sommet : la formation choisie, si elle a quelqu'un au-dessus d'elle, ou
    /// les unités choisies, qui en feraient un groupe. `None` : personne, ou un navire ou un aéronef déjà seul.
    pub fn detachement(&self, choix: &Choix) -> Option<Cible> {
        match self.choisie(choix.tous) {
            Some(f) => self.formations.get(&f)?.parent.map(|_| Cible::Formation(f)),
            None => {
                let unites = self.rangs(choix)?;
                (unites.len() > 1 || !self.sans_formation(choix)).then_some(Cible::Unites(unites))
            }
        }
    }

    /// Qui un ordre Rattacher mettrait sous la formation `a` : la formation choisie, si elle est d'un échelon plus
    /// petit ; sinon ses unités, une par une, si ce n'est qu'un groupe ad hoc, ou celles qu'on a choisies. `None` :
    /// `a` ne peut pas les prendre, ou les a déjà.
    pub fn rattachement(&self, choix: &Choix, a: u32) -> Option<Cible> {
        self.accueil(choix, self.choisie(choix.tous), self.rangs(choix).as_deref(), a)
    }

    /// Le même, la sélection déjà lue : la formation qu'elle est toute, et ses unités. Comme le serveur : un groupe naval
    /// ne prend que des navires, des aéronefs et des patrouilles ; une patrouille, que des aéronefs.
    fn accueil(&self, choix: &Choix, choisie: Option<u32>, unites: Option<&[u32]>, a: u32) -> Option<Cible> {
        let chef = self.formations.get(&a)?;
        let admis = |u: &u32| match chef.echelon {
            Echelon::GroupeNaval => choix.navires.contains(u) || choix.aeronefs.contains(u),
            Echelon::Patrouille => choix.aeronefs.contains(u),
            _ => true,
        };
        if let Some(f) = choisie {
            let x = self.formations.get(&f)?;
            if x.parent == Some(a) || self.chaine(a).contains(&f) {
                return None;
            }
            let dessous = match chef.echelon {
                Echelon::GroupeNaval => x.echelon == Echelon::Patrouille,
                Echelon::Patrouille => false,
                grand => grand > x.echelon,
            };
            if dessous {
                return Some(Cible::Formation(f));
            }
            if x.modele.is_some() || !self.subordonnees(f).is_empty() {
                return None;
            }
        }
        let unites: Vec<u32> = unites?.iter().copied().filter(admis).collect();
        unites.iter().any(|u| self.formation_de(*u) != Some(a)).then_some(Cible::Unites(unites))
    }

    /// Formations qu'aucune autre connue ne commande : une dont la supérieure n'est pas encore reçue en est, en attendant.
    fn sommets(&self) -> impl Iterator<Item = &FormationVue> {
        self.formations.values().filter(|f| f.parent.is_none_or(|p| !self.formations.contains_key(&p)))
    }

    /// Ce qu'il faut déplier pour voir la formation `f` : ses supérieures, et les commandements de son régiment.
    pub fn au_dessus(&self, f: u32, c: Option<&Catalogue>) -> Vec<Noeud> {
        let chaine = self.chaine(f);
        let regiment = chaine.last().and_then(|x| self.formations.get(x)?.regiment);
        let commandements = c.map_or(Vec::new(), |c| superieurs(c, regiment));
        let hauts = commandements.into_iter().map(|x| Noeud::Commandement(x.0));
        chaine.into_iter().skip(1).map(Noeud::Formation).chain(hauts).collect()
    }

    /// Ce qui commande toute la sélection `unites`, du plus proche au sommet : ce qui est au-dessus de la formation
    /// `choisie`, si elle en est une ; sinon le premier échelon commun à toutes ses unités, formation ou commandement, et ce
    /// qui est au-dessus de lui. Vide : rien ne les commande toutes, ou l'une n'est d'aucune formation.
    pub fn hierarchie(&self, unites: &BTreeSet<u32>, choisie: Option<u32>, c: Option<&Catalogue>) -> Vec<Noeud> {
        if let Some(f) = choisie {
            return self.au_dessus(f, c);
        }
        let formations: Option<BTreeSet<u32>> = unites.iter().map(|u| self.formation_de(*u)).collect();
        let siens = |f: u32| -> Vec<Noeud> {
            let elle = std::iter::once(Noeud::Formation(f));
            elle.chain(self.au_dessus(f, c)).collect()
        };
        let mut chaines = formations.into_iter().flatten().map(siens);
        let mut communs = chaines.next().unwrap_or_default();
        for autre in chaines {
            // Ce qui est au-dessus d'un échelon commun l'est aussi.
            let debut = communs.iter().position(|n| autre.contains(n)).unwrap_or(communs.len());
            communs.drain(..debut);
            if communs.is_empty() {
                break;
            }
        }
        communs
    }

    /// Rangées du menu : les formations au sommet, rangées, et sous chaque nœud déplié ses subordonnées. Sans commandement
    /// au catalogue, par lieu.
    pub fn rangees(&self, vu: &Vu, choix: &Choix, c: Option<&Catalogue>, noms: &Noms) -> Vec<Rangee> {
        // Lues une fois : la sélection peut compter tout un régiment.
        let (choisie, unites) = (self.choisie(choix.tous), self.rangs(choix));
        let page = Page { o: self, vu, choix, choisie, unites, noms };
        match c.filter(|c| vu.rangement == Rangement::ParCommandement && !c.commandements().is_empty()) {
            Some(c) => page.par_commandement(c),
            None => page.par_lieu(),
        }
    }
}

/// Le menu qui s'écrit.
struct Page<'a> {
    o: &'a Organigramme,
    vu: &'a Vu,
    choix: &'a Choix<'a>,
    /// La formation qu'est toute la sélection, et ses unités.
    choisie: Option<u32>,
    unites: Option<Vec<u32>>,
    noms: &'a Noms<'a>,
}

impl Page<'_> {
    /// Chaque commandement, ses subordonnés dans l'ordre du catalogue, puis ses régiments ; à la fin, les formations sans
    /// régiment.
    fn par_commandement(&self, c: &Catalogue) -> Vec<Rangee> {
        let mut siennes: BTreeMap<Option<IdCommandement>, Vec<&FormationVue>> = BTreeMap::new();
        let mut effectifs: BTreeMap<IdCommandement, u32> = BTreeMap::new();
        for f in self.o.sommets() {
            let hauts = superieurs(c, f.regiment);
            siennes.entry(hauts.first().copied()).or_default().push(f);
            let effectif = self.o.effectif(f.numero);
            hauts.into_iter().for_each(|x| *effectifs.entry(x).or_default() += effectif);
        }
        let sous = |x: Option<IdCommandement>| {
            let tous = (0..).map(IdCommandement).zip(c.commandements());
            let mut v: Vec<_> = tous.filter(|(id, y)| y.parent == x && effectifs.contains_key(id)).collect();
            v.sort_by_key(|(_, y)| y.rang);
            v
        };
        let mut v = Vec::new();
        let mut pile: Vec<(IdCommandement, &Commandement, u8)> =
            sous(None).into_iter().rev().map(|(id, x)| (id, x, 0)).collect();
        while let Some((id, x, profondeur)) = pile.pop() {
            let depliee = self.vu.deplies.contains(&Noeud::Commandement(id.0));
            let effectif = effectifs.get(&id).copied().unwrap_or(0);
            let nom = (self.noms.commandement)(x);
            v.push(Rangee::Commandement(Grade { commandement: id.0, nom, profondeur, effectif, depliee }));
            if depliee {
                // Ses régiments d'abord : ils se lisent sous lui, avant qu'un autre commandement s'ouvre.
                self.formations(siennes.remove(&Some(id)).unwrap_or_default(), profondeur + 1, true, &mut v);
                pile.extend(sous(Some(id)).into_iter().rev().map(|(id, x)| (id, x, profondeur + 1)));
            }
        }
        if let Some(seules) = siennes.remove(&None) {
            v.push(Rangee::Lieu("Sans régiment".to_owned()));
            self.formations(seules, 0, true, &mut v);
        }
        v
    }

    fn par_lieu(&self) -> Vec<Rangee> {
        let mut lieux: BTreeMap<Lieu, Vec<&FormationVue>> = BTreeMap::new();
        for f in self.o.sommets() {
            let lieu = match (f.echelon, f.navire) {
                (Echelon::GroupeNaval, _) => Lieu::EnMer,
                (Echelon::Patrouille, _) => Lieu::Aeronefs,
                (_, Some(n)) => Lieu::ABord(n),
                (_, None) => Lieu::ATerre,
            };
            lieux.entry(lieu).or_default().push(f);
        }
        let mut v = Vec::new();
        for (lieu, hautes) in lieux {
            v.push(Rangee::Lieu(match lieu {
                Lieu::ATerre => "À terre".to_owned(),
                Lieu::EnMer => "En mer".to_owned(),
                Lieu::Aeronefs => "Aéronefs".to_owned(),
                Lieu::ABord(n) => format!("À bord : {}", (self.noms.navire)(n)),
            }));
            self.formations(hautes, 0, false, &mut v);
        }
        v
    }

    /// Les formations `hautes`, les plus grandes d'abord, et ce qui est déplié sous elles ; `ou` : dire à bord de quel
    /// navire elles sont.
    fn formations(&self, mut hautes: Vec<&FormationVue>, profondeur: u8, ou: bool, v: &mut Vec<Rangee>) {
        hautes.sort_by_key(|f| (Reverse(f.echelon), f.regiment, f.numero));
        // En profondeur d'abord : la dernière empilée se montre la première.
        let mut pile: Vec<(u32, u8)> = hautes.into_iter().rev().map(|f| (f.numero, 0)).collect();
        while let Some((f, sous_le_sommet)) = pile.pop() {
            let Some(x) = self.o.formations.get(&f) else { continue };
            let sous = self.o.subordonnees(f);
            let depliee = (!sous.is_empty()).then(|| self.vu.deplies.contains(&Noeud::Formation(f)));
            let sommet = sous_le_sommet == 0;
            let (choix, unites) = (self.choix, self.unites.as_deref());
            v.push(Rangee::Formation(Ligne {
                formation: f,
                modele: x.modele,
                nom: (self.noms.formation)(f, sommet),
                a_bord: x.navire.filter(|_| ou && sommet).map_or_else(String::new, self.noms.navire),
                profondeur: profondeur + sous_le_sommet,
                effectif: self.o.effectif(f),
                depliee,
                ordre: ordre(x.consigne),
                choisie: self.choisie == Some(f),
                accueille: self.vu.rattacher && self.o.accueil(choix, self.choisie, unites, f).is_some(),
            }));
            // Un cycle (impossible, le serveur le refuse) ne bouclerait pas.
            if depliee == Some(true) && sous_le_sommet < 8 {
                pile.extend(sous.into_iter().rev().map(|f| (f, sous_le_sommet + 1)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{armee, f, organigramme};
    use super::*;

    fn ens(n: &[u32]) -> BTreeSet<u32> {
        n.iter().copied().collect()
    }

    /// Ces numéros ; de 90 à 94, des navires ; de 95 à 98, des aéronefs.
    fn choix(tous: &BTreeSet<u32>) -> Choix<'_> {
        let parmi = |de: std::ops::Range<u32>| tous.iter().copied().filter(|n| de.contains(n)).collect();
        Choix { tous, navires: parmi(90..95), aeronefs: parmi(95..99) }
    }

    fn detachement(o: &Organigramme, n: &[u32]) -> Option<Cible> {
        o.detachement(&choix(&ens(n)))
    }

    fn rattachement(o: &Organigramme, n: &[u32], a: u32) -> Option<Cible> {
        o.rattachement(&choix(&ens(n)), a)
    }

    /// Le menu en lignes : « 0 formation 1 (2) + Tenir », ou un lieu ; `*` : choisie, `<` : accueille.
    fn lignes(o: &Organigramme, vu: &Vu, choisies: &[u32], c: Option<&Catalogue>) -> Vec<String> {
        let formation = |f: u32, complet: bool| format!("{f}{}", if complet { "!" } else { "" });
        let noms = Noms { formation: &formation, navire: &|n| format!("navire {n}"), commandement: &|c| c.id.clone() };
        let ligne = |r| match r {
            Rangee::Lieu(l) => l,
            Rangee::Commandement(g) => {
                let signe = if g.depliee { "-" } else { "+" };
                format!("{}{signe}{} ({})", " ".repeat(g.profondeur.into()), g.nom, g.effectif)
            }
            Rangee::Formation(l) => {
                let signe = l.depliee.map_or("", |d| if d { "-" } else { "+" });
                let marques = format!("{}{}", if l.choisie { "*" } else { "" }, if l.accueille { "<" } else { "" });
                let ou = if l.a_bord.is_empty() { String::new() } else { format!(" à bord de {}", l.a_bord) };
                let retrait = " ".repeat(l.profondeur.into());
                format!("{retrait}{signe}{} ({}) {}{marques}{ou}", l.nom, l.effectif, l.ordre)
            }
        };
        o.rangees(vu, &choix(&ens(choisies)), c, &noms).into_iter().map(ligne).collect()
    }

    /// Le menu rangé par lieu, ces formations dépliées.
    fn menu(o: &Organigramme, deplies: &[u32], choisies: &[u32], rattacher: bool) -> Vec<String> {
        let deplies = deplies.iter().copied().map(Noeud::Formation).collect();
        lignes(o, &Vu { rangement: Rangement::ParLieu, deplies, rattacher }, choisies, None)
    }

    #[test]
    fn l_arbre_se_deplie_et_range_les_formations_par_lieu() {
        let mut o = organigramme();
        assert_eq!(menu(&o, &[], &[], false), ["À terre", "+0! (8) Tenir", "5! (1) Tenir"]);
        // Dépliée, dans l'ordre ; le deuxième groupe est choisi.
        let v = menu(&o, &[0, 3], &[20, 21, 22], false);
        assert_eq!(v, ["À terre", "-0! (8) Tenir", " +1 (3) Tenir", " -3 (3) Tenir*", "  4 (3) Tenir", "5! (1) Tenir"]);
        // Un régiment à bord d'un navire, sous lui ; à terre d'abord.
        let mut regiment = f(6, Echelon::Regiment, None, 0, &[(200, 210)]);
        (regiment.navire, regiment.consigne) = (Some(90), CONSIGNE_REJOINDRE);
        o.recevoir(vec![regiment]);
        let v = menu(&o, &[], &[], false);
        assert_eq!(v, ["À terre", "+0! (8) Tenir", "5! (1) Tenir", "À bord : navire 90", "6! (10) Rejoindre"]);
        assert_eq!(o.embarquees(&ens(&[10, 200, 201, 999])), [(200, 90), (201, 90)].into());
    }

    #[test]
    fn par_commandement_l_armee_se_deplie_de_l_etat_major_au_groupe() {
        let (c, o) = armee();
        let vu = |deplies: Vec<Noeud>| Vu { deplies: deplies.into_iter().collect(), ..Vu::default() };
        assert_eq!(lignes(&o, &vu(Vec::new()), &[], Some(&c)), ["+armees (10)", "Sans régiment", "5! (1) Tenir"]);
        // Tout ce qu'il faut pour voir un groupe : ses supérieures, puis la brigade et l'état-major ; la marine d'abord.
        let au_dessus = o.au_dessus(4, Some(&c));
        let [f3, f0] = [3, 0].map(Noeud::Formation);
        assert_eq!(au_dessus, [f3, f0, Noeud::Commandement(1), Noeud::Commandement(0)]);
        let v = lignes(&o, &vu(au_dessus), &[20, 21, 22], Some(&c));
        let attendu = [
            "-armees (10)",
            " +marine (2)",
            " -brigade (8)",
            "  -0! (8) Tenir à bord de navire 90",
            "   +1 (3) Tenir",
            "   -3 (3) Tenir*",
            "    4 (3) Tenir",
            "Sans régiment",
            "5! (1) Tenir",
        ];
        assert_eq!(v, attendu);
        // Sans commandement au catalogue, par lieu.
        assert_eq!(lignes(&o, &vu(Vec::new()), &[], None)[0], "À terre");
    }

    #[test]
    fn la_hierarchie_va_du_premier_echelon_commun_au_sommet() {
        let (c, o) = armee();
        let hierarchie = |n: &[u32]| o.hierarchie(&ens(n), o.choisie(&ens(n)), Some(&c));
        let [f0, f1, f2, f3] = [0, 1, 2, 3].map(Noeud::Formation);
        let [armees, brigade] = [0, 1].map(Noeud::Commandement);
        // Un homme : son groupe d'abord. Le groupe entier est aussi toute sa section : ce qui est au-dessus d'elle.
        assert_eq!(hierarchie(&[11]), [f2, f1, f0, brigade, armees]);
        assert_eq!(hierarchie(&[10, 11, 12]), [f0, brigade, armees]);
        assert_eq!(hierarchie(&[20]), [Noeud::Formation(4), f3, f0, brigade, armees]);
        // De deux sections : leur compagnie ; toute la compagnie : sa brigade ; un homme et un navire : l'état-major.
        assert_eq!(hierarchie(&[10, 21]), [f0, brigade, armees]);
        assert_eq!(hierarchie(&[10, 11, 12, 20, 21, 22, 100, 101]), [brigade, armees]);
        assert_eq!(hierarchie(&[10, 90]), [armees]);
        // Le groupe ad hoc n'est à personne ; une unité sans formation, une sélection vide non plus.
        for n in [&[30][..], &[10, 30], &[10, 999], &[]] {
            assert!(hierarchie(n).is_empty(), "{n:?}");
        }
        // Sans catalogue, jusqu'à la formation au sommet.
        assert_eq!(o.hierarchie(&ens(&[10, 21]), None, None), [f0]);
    }

    #[test]
    fn qui_se_detache() {
        let o = organigramme();
        // La section 3, réduite à son groupe : elle entière.
        assert_eq!(detachement(&o, &[20, 21, 22]), Some(Cible::Formation(3)));
        // Deux soldats d'un groupe : eux seuls, sans le train 99 choisi avec eux.
        assert_eq!(detachement(&o, &[10, 11, 99]), Some(Cible::Unites(vec![10, 11])));
        // Au sommet, un train, un navire déjà seul : personne. Deux navires seuls feront un groupe naval.
        for n in [&[30][..], &[99], &[90], &[]] {
            assert_eq!(detachement(&o, n), None, "{n:?}");
        }
        assert_eq!(detachement(&o, &[90, 91]), Some(Cible::Unites(vec![90, 91])));
        assert!(o.sans_formation(&choix(&ens(&[90, 91]))) && !o.sans_formation(&choix(&ens(&[10, 90]))));
    }

    #[test]
    fn groupes_navals_et_patrouilles() {
        let mut o = organigramme();
        o.recevoir(vec![
            f(6, Echelon::GroupeNaval, None, 1, &[(90, 92)]),
            f(7, Echelon::Patrouille, None, 1, &[(95, 97)]),
            f(8, Echelon::Regiment, None, 0, &[(200, 210)]),
        ]);
        let v = menu(&o, &[], &[], false);
        assert_eq!(v[0], "À terre");
        assert_eq!(v[v.len() - 4..], ["En mer", "6! (2) Tenir", "Aéronefs", "7! (2) Tenir"]);
        // La patrouille : à un groupe naval ou à un régiment ; le groupe naval, à personne.
        assert_eq!(rattachement(&o, &[95, 96], 6), Some(Cible::Formation(7)));
        assert_eq!(rattachement(&o, &[95, 96], 8), Some(Cible::Formation(7)));
        assert_eq!(rattachement(&o, &[90, 91], 7), None);
        // Un à un : à la mer, des navires et des aéronefs ; en patrouille, des aéronefs.
        assert_eq!(rattachement(&o, &[10, 93, 98], 6), Some(Cible::Unites(vec![93, 98])));
        assert_eq!(rattachement(&o, &[10, 93, 98], 7), Some(Cible::Unites(vec![98])));
        assert_eq!(rattachement(&o, &[10, 93], 7), None);
        assert_eq!(rattachement(&o, &[10, 11], 6), None);
    }

    #[test]
    fn qui_se_rattache_et_ou() {
        let mut o = organigramme();
        let section = [20, 21, 22];
        // Une section : à un échelon plus grand que le sien, pas à celui qui la commande déjà, ni à elle-même.
        o.recevoir(vec![f(6, Echelon::Regiment, None, 0, &[(200, 210)])]);
        assert_eq!(rattachement(&o, &section, 6), Some(Cible::Formation(3)));
        for a in [0, 1, 3, 4, 5, 77] {
            assert_eq!(rattachement(&o, &section, a), None, "{a}");
        }
        // Un groupe ad hoc : tout entier à une section, homme par homme à un groupe.
        assert_eq!(rattachement(&o, &[30], 1), Some(Cible::Formation(5)));
        assert_eq!(rattachement(&o, &[30], 2), Some(Cible::Unites(vec![30])));
        // Quelques soldats : à n'importe quelle autre formation.
        assert_eq!(rattachement(&o, &[10, 11], 4), Some(Cible::Unites(vec![10, 11])));
        assert_eq!(rattachement(&o, &[10, 11], 2), None);
        // Le menu montre qui accueille.
        let v = menu(&o, &[], &[30], true);
        assert_eq!(v, ["À terre", "6! (10) Tenir<", "+0! (8) Tenir<", "5! (1) Tenir*"]);
    }
}
