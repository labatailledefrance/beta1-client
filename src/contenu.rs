//! Contenu d'un véhicule, d'un aéronef, d'un navire ou d'un train (D-03, G-06) : qui est à bord, formation par formation, ce
//! qui est sur son pont, et ce qu'il porte. Le tout en arbre repliable ([`crate::cargaison`]) : un porte-hélicoptères a toute
//! une brigade. Le panneau est dans l'interface.

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::protocol::{PassagerVue, Sorte};

use crate::app::SelectionRes;
use crate::cargaison::{Chose, Contenu, Ligne, Mots, Noeud};
use crate::nombres::milliers;
use crate::organigramme::Organigramme;
use crate::state::ClientState;

/// Au plus tant d'unités à bord : leurs formations se montrent dépliées.
const DEPLIEES: usize = 40;

/// Ce que montre le panneau.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub titre: String,
    /// Combien sont à bord, et combien de places.
    pub places: String,
    /// Titre et lignes de chaque partie.
    pub parties: Vec<(&'static str, Vec<Ligne>)>,
}

/// Le porteur `n` : son nom, combien d'unités il a à bord, et ses places, personnes et véhicules.
struct Porteur {
    nom: String,
    a_bord: usize,
    hommes: u16,
    vehicules: u16,
}

/// Le seul choisi, s'il peut avoir quelqu'un ou quelque chose à bord.
pub fn choisi(s: &ClientState, sel: &SelectionRes) -> Option<u32> {
    let choisis = &sel.selection.0;
    let n = *choisis.first().filter(|_| choisis.len() == 1)?;
    porteur(s, sel, n).map(|_| n)
}

fn porteur(s: &ClientState, sel: &SelectionRes, n: u32) -> Option<Porteur> {
    let c = s.catalogue.as_ref()?;
    let textes = sel.textes.as_ref()?;
    if let Some(u) = sel.connues.unites(&s.unites).iter().find(|u| u.numero == n) {
        let v = c.unites().get(usize::from(u.genre))?.vehicule.as_ref()?;
        let nom = textes.nom_unite(c, u.genre);
        let a_bord = u.vehicule.map_or(0, |e| usize::from(e.passagers));
        return (v.places > 0 || v.fret.is_some()).then_some(Porteur { nom, a_bord, hommes: v.places, vehicules: 0 });
    }
    if let Some(a) = sel.connues.aeronefs(&s.aeronefs).iter().find(|a| a.numero == n) {
        let t = c.aeronefs().get(usize::from(a.genre))?;
        let (nom, a_bord) = (textes.nom_aeronef(c, a.genre), usize::from(a.passagers));
        return (t.places > 0 || t.fret.is_some()).then_some(Porteur { nom, a_bord, hommes: t.places, vehicules: 0 });
    }
    let nom = || s.nom_de(textes, n);
    if let Some(x) = sel.connues.navires(&s.navires).iter().find(|x| x.numero == n) {
        let t = c.navires().get(usize::from(x.genre))?;
        let nom = nom().unwrap_or_else(|| textes.nom_navire(c, x.genre));
        return Some(Porteur { nom, a_bord: x.unites.into(), hommes: t.passagers, vehicules: t.vehicules });
    }
    let x = s.trains.iter().find(|x| x.numero == n)?;
    let t = c.trains().get(usize::from(x.genre))?;
    let nom = nom().unwrap_or_else(|| "Train".to_owned());
    Some(Porteur { nom, a_bord: x.unites.into(), hommes: t.passagers, vehicules: t.vehicules })
}

/// La page du porteur `n` ; `deplie` : ce qu'un clic a déplié, ou replié. `None` : on ne le connaît plus.
pub fn page(s: &ClientState, sel: &SelectionRes, n: u32, deplie: impl Fn(Noeud) -> bool) -> Option<Page> {
    let (p, c, textes) = (porteur(s, sel, n)?, s.catalogue.as_ref()?, sel.textes.as_ref()?);
    // La dernière liste reçue ne vaut que s'il compte encore du monde.
    let passagers = s.passagers.get(&n).filter(|_| p.a_bord > 0).map(Vec::as_slice).unwrap_or_default();
    let peu = passagers.len() <= DEPLIEES;
    let ouvert = |x: Noeud| deplie(x) != (peu && matches!(x, Noeud::Formation(_)));
    let mots = Mots { catalogue: Some(c), textes };
    let noms = Noms {
        unite: &|genre| textes.nom_unite(c, genre),
        formation: &|f, complet| s.nom_de_formation(textes, f, complet),
    };
    let mut a_bord = unites(passagers, &s.organigramme, &noms, &ouvert);
    if p.a_bord > 0 && passagers.is_empty() {
        a_bord.push(Ligne::simple("Liste en cours…", ""));
    }
    let mut sur_le_pont: BTreeMap<u16, usize> = BTreeMap::new();
    for a in s.aeronefs.iter().filter(|a| a.pont == Some(n)) {
        *sur_le_pont.entry(a.genre).or_default() += 1;
    }
    let aeronef = |(g, k)| compte(textes.nom_aeronef(c, g), k, 0).nommant(Chose::Type(Sorte::Aeronef, g));
    let sur_le_pont = sur_le_pont.into_iter().map(aeronef).collect();
    let mut stocks = Contenu::des_vehicules(&[n], &s.cargaisons).map(|x| x.arbre(mots, &ouvert)).unwrap_or_default();
    stocks.extend(Contenu::des_cales(&[n], &s.cales).arbre(mots, &ouvert));
    let soute = s.soutes.iter().find(|d| d.navire == Some(n)).map(|d| d.stocks.as_slice()).unwrap_or_default();
    let soute = soute.iter().filter(|x| x.1 > 0.0).map(|&(r, q)| mots.simple(r, q)).collect();
    let vehicule = |x: &&PassagerVue| c.unites().get(usize::from(x.genre)).is_some_and(|t| t.vehicule.is_some());
    let vehicules = passagers.iter().filter(vehicule).count();
    let mut parties = vec![("À bord", a_bord), ("Sur le pont", sur_le_pont)];
    parties.extend([("Stocks", stocks), ("Soute d'aviation", soute)]);
    parties.retain(|x| !x.1.is_empty());
    Some(Page { places: places(&p, passagers.len() - vehicules, vehicules), titre: p.nom, parties })
}

/// Combien sont à bord, et combien de places il a.
fn places(p: &Porteur, hommes: usize, vehicules: usize) -> String {
    let s = |n: usize| if n > 1 { "s" } else { "" };
    let compte = |n: usize, quoi: &str, places: u16| {
        format!("{} {quoi}{} à bord pour {} place{}", milliers(n as u64), s(n), places, s(places.into()))
    };
    let mut v = Vec::new();
    if p.hommes > 0 {
        v.push(compte(hommes, "personne", p.hommes));
    }
    if p.vehicules > 0 || vehicules > 0 {
        v.push(compte(vehicules, "véhicule", p.vehicules));
    }
    v.join(" · ")
}

/// Une ligne « Fusilier ×6 ».
fn compte(nom: String, n: usize, niveau: u8) -> Ligne {
    Ligne { niveau, ..Ligne::simple(nom, format!("×{n}")) }
}

/// De quoi nommer les unités et les formations (vrai : avec celles au-dessus d'elle).
struct Noms<'a> {
    unite: &'a dyn Fn(u16) -> String,
    formation: &'a dyn Fn(u32, bool) -> String,
}

/// Ce qui est à bord, rangé par formation.
#[derive(Default)]
struct Rangs {
    /// Unités de chaque formation elle-même, par type.
    directes: BTreeMap<Option<u32>, BTreeMap<u16, usize>>,
    /// Unités de chaque formation, subordonnées comprises.
    totaux: BTreeMap<u32, usize>,
    /// Subordonnées de chaque formation qui ont du monde à bord.
    sous: BTreeMap<u32, BTreeSet<u32>>,
    sommets: BTreeSet<u32>,
}

/// Unités à bord, formation par formation : la plus haute d'abord, celles qu'elle commande dessous.
fn unites(passagers: &[PassagerVue], o: &Organigramme, noms: &Noms, ouvert: &impl Fn(Noeud) -> bool) -> Vec<Ligne> {
    let mut r = Rangs::default();
    for p in passagers {
        *r.directes.entry(o.formation_de(p.numero)).or_default().entry(p.genre).or_default() += 1;
    }
    for (f, genres) in &r.directes {
        let chaine = f.map_or(Vec::new(), |f| o.chaine(f));
        for x in &chaine {
            *r.totaux.entry(*x).or_default() += genres.values().sum::<usize>();
        }
        for x in chaine.windows(2) {
            r.sous.entry(x[1]).or_default().insert(x[0]);
        }
        r.sommets.extend(chaine.last());
    }
    let mut v = Vec::new();
    // Celle à montrer, son retrait ; les suivantes au-dessous.
    let mut pile: Vec<(u32, u8)> = r.sommets.iter().rev().map(|f| (r.entiere(*f), 0)).collect();
    while let Some((f, niveau)) = pile.pop() {
        let noeud = Noeud::Formation(Some(f));
        let total = r.totaux.get(&f).copied().unwrap_or(0);
        let tete = Ligne::simple((noms.formation)(f, niveau == 0), milliers(total as u64));
        v.push(Ligne { niveau, noeud: Some((noeud, ouvert(noeud))), ..tete });
        if ouvert(noeud) {
            v.extend(r.types(Some(f), noms, niveau + 1));
            pile.extend(r.sous.get(&f).into_iter().flatten().rev().map(|x| (*x, niveau + 1)));
        }
    }
    let seules: usize = r.directes.get(&None).map_or(0, |g| g.values().sum());
    if seules > 0 {
        let noeud = Noeud::Formation(None);
        let tete = Ligne::simple("Sans formation", milliers(seules as u64));
        v.push(Ligne { noeud: Some((noeud, ouvert(noeud))), ..tete });
        if ouvert(noeud) {
            v.extend(r.types(None, noms, 1));
        }
    }
    v
}

impl Rangs {
    /// La plus petite formation qui a tout ce que `f` a à bord : d'un régiment dont une seule section est là, la section.
    fn entiere(&self, mut f: u32) -> u32 {
        while !self.directes.contains_key(&Some(f))
            && let Some(sous) = self.sous.get(&f).filter(|x| x.len() == 1)
            && let Some(seule) = sous.first()
        {
            f = *seule;
        }
        f
    }

    /// Les unités de cette formation elle-même, par type.
    fn types(&self, f: Option<u32>, noms: &Noms, niveau: u8) -> Vec<Ligne> {
        let genres = self.directes.get(&f).into_iter().flatten();
        let unite =
            |(g, n): (&u16, &usize)| compte((noms.unite)(*g), *n, niveau).nommant(Chose::Type(Sorte::Unite, *g));
        genres.map(unite).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organigramme::tests::organigramme;

    fn passagers(numeros: &[(u32, u16)]) -> Vec<PassagerVue> {
        numeros.iter().map(|&(numero, genre)| PassagerVue { numero, genre, etat: 0 }).collect()
    }

    /// Lignes en « niveau nom quantité ».
    fn lire(p: &[(u32, u16)], ouvert: impl Fn(Noeud) -> bool) -> Vec<String> {
        let noms = Noms {
            unite: &|g| format!("type {g}"),
            formation: &|f, complet| format!("formation {f}{}", if complet { " entière" } else { "" }),
        };
        let v = unites(&passagers(p), &organigramme(), &noms, &ouvert);
        v.iter().map(|l| format!("{} {} {}", l.niveau, l.nom, l.quantite)).collect()
    }

    #[test]
    fn les_passagers_se_rangent_par_formation() {
        let tous = [(10, 1), (11, 1), (12, 2), (20, 1), (100, 3), (99, 1)];
        assert_eq!(lire(&tous, |_| false), ["0 formation 0 entière 5", "0 Sans formation 1"]);
        assert_eq!(
            lire(&tous, |_| true),
            [
                "0 formation 0 entière 5",
                "1 type 3 ×1",
                "1 formation 1 3",
                "2 formation 2 3",
                "3 type 1 ×2",
                "3 type 2 ×1",
                "1 formation 3 1",
                "2 formation 4 1",
                "3 type 1 ×1",
                "0 Sans formation 1",
                "1 type 1 ×1",
            ]
        );
        // Un seul groupe à bord : lui, sans dérouler sa compagnie et sa section.
        assert_eq!(lire(&[(10, 1), (11, 1)], |_| true), ["0 formation 2 entière 2", "1 type 1 ×2"]);
        assert_eq!(lire(&[], |_| true), Vec::<String>::new());
    }

    #[test]
    fn les_places_se_disent_en_mots() {
        let p = Porteur { nom: String::new(), a_bord: 3, hommes: 900, vehicules: 62 };
        assert_eq!(places(&p, 812, 1), "812 personnes à bord pour 900 places · 1 véhicule à bord pour 62 places");
        let camion = Porteur { hommes: 11, vehicules: 0, ..p };
        assert_eq!(places(&camion, 0, 0), "0 personne à bord pour 11 places");
    }
}
