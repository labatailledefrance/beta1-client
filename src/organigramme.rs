//! Organigramme (D-01) côté client (logique pure, testée en natif) : les formations reçues
//! du serveur (groupe, section, compagnie, régiment, groupe naval,
//! patrouille d'aéronefs), leurs unités et leur nom.
//!
//! Le serveur envoie chaque formation quand elle change ([`ServerMessage::Organigramme`]) :
//! sa formation supérieure et ses membres directs, en plages de numéros. Ses unités sont
//! celles de ses membres et de ses subordonnées. Choisir une formation, c'est choisir toutes
//! ses unités ; un ordre donné à toute la sélection part alors à la formation, et le chef du
//! serveur le décompose ([`Organigramme::choisie`]).
//!
//! [`ServerMessage::Organigramme`]: beta1_common::protocol::ServerMessage::Organigramme

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::catalogue::{Catalogue, Echelon, IdRegiment};
use beta1_common::protocol::FormationVue;

use crate::textes::Textes;

pub mod arbre;

/// Formations connues, par numéro, et leurs index (refaits à chaque envoi du serveur).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Organigramme {
    /// Formations, dissoutes retirées.
    pub formations: BTreeMap<u32, FormationVue>,
    /// Formation de chaque unité (membre direct).
    par_unite: BTreeMap<u32, u32>,
    /// Subordonnées de chaque formation, numéros croissants.
    enfants: BTreeMap<u32, Vec<u32>>,
    /// Envois du serveur reçus.
    version: u64,
}

impl Organigramme {
    /// Applique un envoi du serveur : chaque formation remplace la précédente ; une dissoute
    /// est oubliée.
    pub fn recevoir(&mut self, formations: Vec<FormationVue>) {
        for f in formations {
            if f.dissoute {
                self.formations.remove(&f.numero);
            } else {
                self.formations.insert(f.numero, f);
            }
        }
        self.version += 1;
        self.par_unite.clear();
        self.enfants.clear();
        for f in self.formations.values() {
            self.par_unite.extend(f.membres.cases().map(|u| (u, f.numero)));
            if let Some(p) = f.parent {
                self.enfants.entry(p).or_default().push(f.numero);
            }
        }
    }

    /// Change à chaque envoi du serveur : qui en tire autre chose sait quand le refaire.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Formation dont l'unité est membre directe.
    pub fn formation_de(&self, unite: u32) -> Option<u32> {
        self.par_unite.get(&unite).copied()
    }

    /// Subordonnées directes de `f`, numéros croissants.
    pub fn subordonnees(&self, f: u32) -> Vec<u32> {
        self.enfants.get(&f).cloned().unwrap_or_default()
    }

    /// Unités de `f`, subordonnées comprises.
    pub fn unites(&self, f: u32) -> BTreeSet<u32> {
        let mut v = BTreeSet::new();
        let mut pile = vec![f];
        let mut vues = BTreeSet::new();
        while let Some(x) = pile.pop() {
            // Un cycle (impossible, le serveur le refuse) ne bouclerait pas.
            if !vues.insert(x) {
                continue;
            }
            let Some(fx) = self.formations.get(&x) else { continue };
            v.extend(fx.membres.cases());
            pile.extend(self.subordonnees(x));
        }
        v
    }

    /// `f`, puis ses formations supérieures jusqu'au sommet.
    pub fn chaine(&self, f: u32) -> Vec<u32> {
        let mut v = Vec::new();
        let mut x = Some(f);
        while let Some(n) = x.filter(|n| !v.contains(n)) {
            let Some(fx) = self.formations.get(&n) else { break };
            v.push(n);
            x = fx.parent;
        }
        v
    }

    /// Régiment d'une unité : celui de sa formation, sinon de la plus proche au-dessus qui en a un.
    pub fn regiment_de(&self, unite: u32) -> Option<IdRegiment> {
        let chaine = self.chaine(self.formation_de(unite)?);
        chaine.iter().find_map(|f| self.formations.get(f)?.regiment).map(IdRegiment)
    }

    /// La plus petite formation qui contient toutes ces unités.
    pub fn commune(&self, unites: &BTreeSet<u32>) -> Option<u32> {
        let mut chaines = unites.iter().map(|&u| self.formation_de(u).map(|f| self.chaine(f)));
        let premiere = chaines.next()??;
        let autres: Vec<Vec<u32>> = chaines.collect::<Option<Vec<_>>>()?;
        premiere.into_iter().find(|f| autres.iter().all(|c| c.contains(f)))
    }

    /// La formation dont la sélection est exactement l'ensemble des unités, la plus haute si
    /// plusieurs le sont (une section réduite à un groupe) : un ordre à toute la sélection lui
    /// est donné.
    pub fn choisie(&self, selection: &BTreeSet<u32>) -> Option<u32> {
        let base = self.commune(selection)?;
        let chaine = self.chaine(base);
        chaine.into_iter().take_while(|&f| self.unites(f) == *selection).last()
    }

    /// Nombre de formations connues.
    pub fn len(&self) -> usize {
        self.formations.len()
    }

    /// Aucune formation connue.
    pub fn is_empty(&self) -> bool {
        self.formations.is_empty()
    }

    /// Échelon supérieur de la sélection : si elle est toute une formation, sa formation
    /// supérieure ; sinon, la plus petite formation qui la contient. `None` : rien au-dessus.
    pub fn superieure(&self, selection: &BTreeSet<u32>) -> Option<u32> {
        if selection.is_empty() {
            return None;
        }
        match self.choisie(selection) {
            Some(f) => self.formations.get(&f).and_then(|x| x.parent),
            None => self.commune(selection),
        }
    }

    /// Échelon intermédiaire : la sélection est une part des membres directs d'une formation qui a des subordonnées
    /// (l'infirmier du commandant d'unité). Rend cette formation et tous ses membres directs, son groupe de commandement.
    pub fn commandement_autour(&self, selection: &BTreeSet<u32>) -> Option<(u32, BTreeSet<u32>)> {
        let f = self.commune(selection)?;
        let eux: BTreeSet<u32> = self.formations.get(&f)?.membres.cases().collect();
        let commande = self.formations.values().any(|x| x.parent == Some(f));
        (commande && selection.len() < eux.len() && selection.is_subset(&eux)).then_some((f, eux))
    }

    /// Nom court : « 2e section », « 1er groupe », le régiment pour un régiment, le modèle
    /// pour une formation sans numéro, « Groupe 12 » pour un groupe ad hoc.
    pub fn nom_court(&self, f: u32, c: Option<&Catalogue>, textes: &Textes) -> String {
        let Some(x) = self.formations.get(&f) else { return format!("formation {f}") };
        let regiment = x
            .regiment
            .and_then(|r| c.and_then(|c| c.regiments().get(usize::from(r))))
            .map(|r| textes.texte(&format!("regiment-{}", r.id)));
        if x.echelon == Echelon::Regiment
            && let Some(r) = regiment
        {
            return r;
        }
        if x.ordinal > 0 {
            return ordinal(x.echelon, x.ordinal);
        }
        // Un convoi, une patrouille du scénario : le nom de son régiment, ou son rang parmi celles qu'il a.
        if let Some(r) = regiment.filter(|_| x.modele.is_none() && !x.echelon.a_terre()) {
            let siennes = || self.formations.values().filter(|y| (y.regiment, y.echelon) == (x.regiment, x.echelon));
            let rang = siennes().filter(|y| y.numero <= f).count();
            return if siennes().count() > 1 { ordinal(x.echelon, rang.min(255) as u8) } else { r };
        }
        match x.modele.and_then(|m| c.and_then(|c| c.formations().get(usize::from(m)))) {
            Some(t) => textes.texte(&format!("formation-{}", t.id)),
            None => format!("{} {f}", majuscule(echelon(x.echelon))),
        }
    }

    /// Nom complet, de la formation au sommet, et le régiment s'il n'y est pas déjà :
    /// « 2e section, 1re compagnie, 2e REI ».
    pub fn nom(&self, f: u32, c: Option<&Catalogue>, textes: &Textes) -> String {
        let chaine = self.chaine(f);
        let mut parties: Vec<String> = chaine.iter().map(|&x| self.nom_court(x, c, textes)).collect();
        let sommet = chaine.last().and_then(|x| self.formations.get(x));
        if let Some(s) = sommet.filter(|s| s.echelon != Echelon::Regiment)
            && let Some(r) = s.regiment.and_then(|r| c.and_then(|c| c.regiments().get(usize::from(r))))
        {
            let regiment = textes.texte(&format!("regiment-{}", r.id));
            if parties.last() != Some(&regiment) {
                parties.push(regiment);
            }
        }
        majuscule(&parties.join(", "))
    }
}

/// Nom d'un échelon, au singulier.
pub fn echelon(e: Echelon) -> &'static str {
    match e {
        Echelon::Equipe => "équipe",
        Echelon::Groupe => "groupe",
        Echelon::Patrouille => "patrouille",
        Echelon::Section => "section",
        Echelon::Compagnie => "compagnie",
        Echelon::Regiment => "régiment",
        Echelon::GroupeNaval => "groupe naval",
    }
}

/// « 1er groupe », « 1re section », « 3e compagnie ».
pub fn ordinal(e: Echelon, n: u8) -> String {
    let feminin = matches!(e, Echelon::Equipe | Echelon::Patrouille | Echelon::Section | Echelon::Compagnie);
    let suffixe = match (n, feminin) {
        (1, false) => "er",
        (1, true) => "re",
        _ => "e",
    };
    format!("{n}{suffixe} {}", echelon(e))
}

/// Première lettre en majuscule.
pub(crate) fn majuscule(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |p| p.to_uppercase().chain(c).collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::catalogue::{Commandement, Contenu, IdCommandement, Regiment};
    use beta1_common::protocol::{CONSIGNE_TENIR, Plages};

    pub(crate) fn f(
        numero: u32,
        echelon: Echelon,
        parent: Option<u32>,
        ordinal: u8,
        membres: &[(u32, u32)],
    ) -> FormationVue {
        FormationVue {
            numero,
            modele: None,
            echelon,
            parent,
            ordinal,
            regiment: None,
            membres: Plages(membres.to_vec()),
            consigne: CONSIGNE_TENIR,
            but: None,
            propre: false,
            dissoute: false,
            navire: None,
        }
    }

    /// Une compagnie (0, commandement 100-101) de deux sections (1, 3), chacune d'un groupe
    /// (2 : 10-12, 4 : 20-22), et un groupe ad hoc (5 : 30).
    pub(crate) fn organigramme() -> Organigramme {
        let mut o = Organigramme::default();
        o.recevoir(vec![
            f(0, Echelon::Compagnie, None, 2, &[(100, 102)]),
            f(1, Echelon::Section, Some(0), 1, &[]),
            f(2, Echelon::Groupe, Some(1), 1, &[(10, 13)]),
            f(3, Echelon::Section, Some(0), 2, &[]),
            f(4, Echelon::Groupe, Some(3), 1, &[(20, 23)]),
            f(5, Echelon::Groupe, None, 0, &[(30, 31)]),
        ]);
        o
    }

    /// La même compagnie, d'un régiment d'une brigade (1), encore à bord du navire 90 ; et un groupe naval (6 : 90-91) de
    /// la marine (2). La brigade et la marine dépendent de l'état-major (0) ; le groupe ad hoc, de personne.
    pub(crate) fn armee() -> (Catalogue, Organigramme) {
        let haut = |id: &str, parent: Option<u16>, rang| Commandement {
            id: id.to_owned(),
            parent: parent.map(IdCommandement),
            rang,
        };
        let regiment = |id: &str, x: u16| Regiment {
            id: id.to_owned(),
            moral: 1.0,
            debandade: 1.0,
            commandement: Some(IdCommandement(x)),
        };
        let contenu = Contenu {
            commandements: vec![haut("armees", None, 0), haut("brigade", Some(0), 2), haut("marine", Some(0), 1)],
            regiments: vec![regiment("convoi", 2), regiment("regiment", 1)],
            ..Contenu::default()
        };
        let mut o = organigramme();
        o.recevoir(vec![
            FormationVue { regiment: Some(1), navire: Some(90), ..f(0, Echelon::Compagnie, None, 2, &[(100, 102)]) },
            FormationVue { regiment: Some(0), ..f(6, Echelon::GroupeNaval, None, 0, &[(90, 92)]) },
        ]);
        (Catalogue::new(contenu).unwrap(), o)
    }

    fn ens(v: &[u32]) -> BTreeSet<u32> {
        v.iter().copied().collect()
    }

    #[test]
    fn unites_et_formations() {
        let o = organigramme();
        assert_eq!(o.formation_de(11), Some(2));
        assert_eq!(o.formation_de(101), Some(0));
        assert_eq!(o.formation_de(99), None);
        assert_eq!(o.unites(1), ens(&[10, 11, 12]));
        assert_eq!(o.unites(0), ens(&[10, 11, 12, 20, 21, 22, 100, 101]));
        assert_eq!(o.chaine(4), vec![4, 3, 0]);
        assert_eq!(o.commune(&ens(&[10, 21])), Some(0));
        assert_eq!(o.commune(&ens(&[10, 12])), Some(2));
        assert_eq!(o.commune(&ens(&[10, 30])), None);
    }

    #[test]
    fn le_regiment_d_une_unite_vient_de_ses_formations() {
        let mut o = organigramme();
        let compagnie = FormationVue { regiment: Some(3), ..f(0, Echelon::Compagnie, None, 2, &[(100, 102)]) };
        o.recevoir(vec![compagnie]);
        assert_eq!((o.regiment_de(11), o.regiment_de(100)), (Some(IdRegiment(3)), Some(IdRegiment(3))));
        assert_eq!((o.regiment_de(30), o.regiment_de(99)), (None, None));
    }

    #[test]
    fn le_groupe_de_commandement_passe_avant_la_compagnie() {
        let o = organigramme();
        // L'infirmier du commandant d'unité : tout son groupe, et ensuite seulement la compagnie.
        assert_eq!(o.commandement_autour(&ens(&[101])), Some((0, ens(&[100, 101]))));
        assert_eq!(o.commandement_autour(&ens(&[100, 101])), None);
        assert_eq!(o.superieure(&ens(&[100, 101])), Some(0));
        // Un homme d'un groupe sans subordonnées, un groupe entier, un mélange, un isolé, personne.
        for choix in [&[11][..], &[10, 11, 12], &[11, 101], &[30], &[99], &[]] {
            assert_eq!(o.commandement_autour(&ens(choix)), None, "{choix:?}");
        }
    }

    #[test]
    fn echelon_superieur() {
        let o = organigramme();
        // Une unité : son groupe ; le groupe (et sa section, qui n'a que lui) : la compagnie.
        assert_eq!(o.superieure(&ens(&[11])), Some(2));
        assert_eq!(o.choisie(&ens(&[10, 11, 12])), Some(1));
        assert_eq!(o.superieure(&ens(&[10, 11, 12])), Some(0));
        // Toute la compagnie : rien au-dessus.
        assert_eq!(o.superieure(&o.unites(0)), None);
        assert_eq!(o.choisie(&o.unites(0)), Some(0));
        assert_eq!(o.choisie(&ens(&[10, 11])), None);
        assert_eq!(o.superieure(&ens(&[])), None);
    }

    #[test]
    fn dissoute_oubliee() {
        let mut o = organigramme();
        let mut d = f(5, Echelon::Groupe, None, 0, &[]);
        d.dissoute = true;
        o.recevoir(vec![d]);
        assert!(!o.formations.contains_key(&5));
        assert_eq!(o.formation_de(30), None);
    }

    #[test]
    fn un_convoi_porte_le_nom_de_son_regiment() {
        let regiment = Regiment { id: "rhc-3".into(), moral: 1.0, debandade: 1.0, commandement: None };
        let c = Catalogue::new(Contenu { regiments: vec![regiment], ..Contenu::default() }).unwrap();
        let t = Textes::default();
        let nom = t.texte("regiment-rhc-3");
        let patrouille = |n| FormationVue { regiment: Some(0), ..f(n, Echelon::Patrouille, None, 0, &[(n, n + 2)]) };
        let mut o = Organigramme::default();
        o.recevoir(vec![patrouille(90)]);
        assert_eq!(o.nom(90, Some(&c), &t), majuscule(&nom));
        // Deux patrouilles du même : chacune son rang.
        o.recevoir(vec![patrouille(95)]);
        assert_eq!(o.nom(95, Some(&c), &t), format!("2e patrouille, {nom}"));
    }

    #[test]
    fn noms() {
        let o = organigramme();
        let t = Textes::default();
        assert_eq!(o.nom(2, None, &t), "1er groupe, 1re section, 2e compagnie");
        assert_eq!(o.nom(3, None, &t), "2e section, 2e compagnie");
        assert_eq!(o.nom(5, None, &t), "Groupe 5");
        assert_eq!(ordinal(Echelon::Regiment, 1), "1er régiment");
        assert_eq!(ordinal(Echelon::Equipe, 1), "1re équipe");
        assert_eq!(ordinal(Echelon::Compagnie, 11), "11e compagnie");
        assert_eq!(ordinal(Echelon::Patrouille, 1), "1re patrouille");
        assert_eq!(ordinal(Echelon::GroupeNaval, 1), "1er groupe naval");
    }
}
