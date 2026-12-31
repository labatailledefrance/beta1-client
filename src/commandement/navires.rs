//! Navires choisis (logique pure) : leurs cartes, leur ordre en cours, qui vide qui.

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, IdRessource};
use beta1_common::geo::Pos;
use beta1_common::protocol::{AeronefVue, DepotVue, EtapeConvoi, NavireVue, PhaseVol, TraverseeVue};

use super::{Carte, Etat, OrdreEnCours};
use crate::cargaison::{Chose, Ligne};
use crate::itineraires::{ItineraireRecu, Route};
use crate::nombres::{milliers, quantite};
use crate::selection::Selection;
use crate::symboles::Symbole;
use crate::textes::Textes;

/// Un navire, pour sa carte : à flot, ou en haute mer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bord {
    pub numero: u32,
    pub genre: u16,
    /// Rang dans les navires du scénario.
    pub rang: u16,
    /// Ce qu'il fait, en mots.
    pub etat: &'static str,
    /// Unités, embarcations à bord.
    pub unites: u16,
    pub embarcations: u8,
    /// Stocks à bord (t).
    pub tonnes: u32,
    /// Colons à bord, en haute mer ; à flot, le panneau les dit à part, avec le bouton qui les installe (A-15).
    pub colons: u32,
    /// Barre de vie perdue (sur 255).
    pub perte: u8,
}

impl From<&NavireVue> for Bord {
    fn from(n: &NavireVue) -> Bord {
        let &NavireVue { numero, genre, rang, unites, embarcations, tonnes, perte, .. } = n;
        let etat = crate::selection::marche_navire(n);
        Bord { numero, genre, rang, etat, unites, embarcations, tonnes, colons: 0, perte }
    }
}

impl From<&TraverseeVue> for Bord {
    fn from(t: &TraverseeVue) -> Bord {
        let &TraverseeVue { numero, genre, rang, unites, embarcations, tonnes, colons, .. } = t;
        let etat = match (t.but, t.convoi) {
            (None, _) => "stoppé en haute mer",
            (_, Some(EtapeConvoi::VersRefuge)) => "en haute mer, va chercher des colons",
            (_, Some(EtapeConvoi::VersPort)) => "en haute mer, va débarquer ses colons",
            _ => "en haute mer",
        };
        // En haute mer, aucune explosion ne l'atteint, et il n'y va pas avarié.
        Bord { numero, genre, rang, etat, unites, embarcations, tonnes, colons, perte: 0 }
    }
}

/// Cartes des navires choisis, par type : état, unités à bord ; leurs embarcations et leurs
/// stocks à bord en cargaison. `noms` : le nom de chaque navire du scénario, par rang ; un
/// navire choisi seul de son type porte le sien (« Tonnerre (PHA) »).
pub fn cartes_navires(
    sel: &Selection,
    navires: impl IntoIterator<Item = Bord>,
    c: Option<&Catalogue>,
    textes: &Textes,
    nom_propre: impl Fn(u16) -> Option<String>,
) -> Vec<Carte> {
    let mut par: BTreeMap<u16, (Carte, Bord)> = BTreeMap::new();
    for n in navires.into_iter().filter(|n| sel.0.contains(&n.numero)) {
        let (carte, total) = par.entry(n.genre).or_insert_with(|| {
            let nom = c.map_or_else(|| format!("navire {}", n.genre), |c| textes.nom_navire(c, n.genre));
            let carte = Carte::new((3, n.genre), nom, Symbole::Navire, Etat::Arret);
            (carte, Bord { embarcations: 0, tonnes: 0, colons: 0, ..n })
        });
        carte.compter(n.numero, false);
        carte.avarier(n.perte);
        // Le plus remarquable l'emporte : en navette ou en convoi de colons, puis échoué, puis en route, puis à flot.
        let rang = |e: &Etat| match e {
            Etat::Vol(x) if x.contains(" : ") || x.contains("colons") => 4,
            Etat::Vol("échoué") => 3,
            Etat::Vol("en route" | "en haute mer") => 2,
            Etat::Vol(_) => 1,
            _ => 0,
        };
        if rang(&Etat::Vol(n.etat)) > rang(&carte.etat) {
            carte.etat = Etat::Vol(n.etat);
        }
        *carte.passagers.get_or_insert(0) += u32::from(n.unites);
        total.embarcations = total.embarcations.saturating_add(n.embarcations);
        total.tonnes = total.tonnes.saturating_add(n.tonnes);
        total.colons = total.colons.saturating_add(n.colons);
    }
    par.into_values()
        .map(|(mut carte, total)| {
            let mut a_bord = Vec::new();
            if total.embarcations > 0 {
                a_bord.push(Ligne::simple("Embarcations", total.embarcations.to_string()));
            }
            if total.tonnes > 0 {
                a_bord.push(Ligne::stocks("Stocks", format!("{} t", milliers(u64::from(total.tonnes)))));
            }
            if total.colons > 0 {
                a_bord.push(Ligne::simple("Colons", milliers(u64::from(total.colons))));
            }
            carte.cargaison = (!a_bord.is_empty()).then_some(a_bord);
            if let (1, Some(nom)) = (carte.nombre, nom_propre(total.rang).filter(|n| !n.is_empty())) {
                carte.nom = format!("{nom} ({})", carte.nom);
            }
            carte
        })
        .collect()
}

/// Clé de carte des unités à bord d'un navire, dont on ne sait pas le type.
pub const CLE_A_BORD: u8 = 9;

/// Cartes des unités choisies encore à bord d'un navire (G-06), une par navire, sous son nom : on n'en sait que le
/// nombre.
pub fn cartes_embarquees(par_navire: &BTreeMap<u32, Vec<u32>>, nom: impl Fn(u32) -> Option<String>) -> Vec<Carte> {
    let carte = |(k, (navire, unites)): (usize, (&u32, &Vec<u32>))| {
        let nom = nom(*navire).unwrap_or_else(|| "Navire".to_owned());
        let mut c = Carte::new((CLE_A_BORD, k as u16), nom, Symbole::Infanterie, Etat::Vol("à bord"));
        unites.iter().for_each(|u| c.compter(*u, false));
        c
    };
    par_navire.iter().enumerate().map(carte).collect()
}

/// Carte des unités choisies à bord d'un véhicule ou d'un aéronef ; `None` : il n'y en a pas.
pub fn carte_dans_les_vehicules(unites: &[u32]) -> Option<Carte> {
    unites.first()?;
    let nom = "Dans des véhicules".to_owned();
    let mut c = Carte::new((CLE_A_BORD, u16::MAX), nom, Symbole::Infanterie, Etat::Vol("à bord"));
    unites.iter().for_each(|u| c.compter(*u, false));
    Some(c)
}

/// Soute d'aviation d'un navire choisi seul, ressource par ressource, pour sa carte.
pub fn soute_aviation(numeros: &[u32], soutes: &[DepotVue], c: Option<&Catalogue>, textes: &Textes) -> Vec<Ligne> {
    let [numero] = numeros else { return Vec::new() };
    let Some(d) = soutes.iter().find(|d| d.navire == Some(*numero)) else { return Vec::new() };
    d.stocks
        .iter()
        .map(|&(r, q)| {
            let id = IdRessource(r);
            let nom = c.map_or_else(|| format!("ressource {r}"), |c| textes.nom_ressource(c, id));
            let quantite = quantite(q, c.and_then(|c| c.ressource(id)).map(|t| t.unite));
            Ligne::simple(format!("Pont : {nom}"), quantite).nommant(Chose::Ressource(r))
        })
        .collect()
}

/// Formations à bord des navires choisis (G-06), par leur nom, la plus haute de chacune, dans
/// l'ordre de l'organigramme : au plus `max` noms, puis combien d'autres. Un engin de
/// débarquement n'y compte que pour ce qu'il a pris au navire qu'il vide.
pub fn formations_a_bord(
    sel: &Selection,
    organigramme: &crate::organigramme::Organigramme,
    c: Option<&Catalogue>,
    textes: &Textes,
    max: usize,
) -> Option<String> {
    let o = &organigramme.formations;
    let a_bord = |n: Option<u32>| n.is_some_and(|n| sel.0.contains(&n));
    let hautes: Vec<u32> = o
        .values()
        .filter(|f| a_bord(f.navire) && !f.parent.and_then(|p| o.get(&p)).is_some_and(|p| a_bord(p.navire)))
        .map(|f| f.numero)
        .collect();
    let noms: Vec<String> = hautes.iter().take(max).map(|&f| organigramme.nom(f, c, textes)).collect();
    match hautes.len().saturating_sub(max) {
        _ if noms.is_empty() => None,
        0 => Some(noms.join(", ")),
        reste => Some(format!("{}, et {reste} autre{}", noms.join(", "), if reste > 1 { "s" } else { "" })),
    }
}

/// Un engin libre à moins de cela d'un navire peut le vider sans qu'on l'ait choisi (m).
const PORTEE_ENGINS: f32 = 2000.0;

/// Ce type de navire est un engin de débarquement.
pub fn embarcation(c: Option<&Catalogue>, genre: u16) -> bool {
    c.and_then(|c| c.navires().get(usize::from(genre))).is_some_and(|t| t.embarcation)
}

/// Le navire a des unités ou des stocks à débarquer.
pub fn a_debarquer(n: &NavireVue) -> bool {
    n.unites > 0 || n.tonnes > 0
}

/// Engins de débarquement parmi les navires choisis : ceux qui font la navette.
pub fn engins(sel: &Selection, navires: &[NavireVue], c: Option<&Catalogue>) -> Vec<u32> {
    navires.iter().filter(|n| sel.0.contains(&n.numero) && embarcation(c, n.genre)).map(|n| n.numero).collect()
}

/// Ce type de navire a un pont où un hélicoptère se pose.
pub fn a_un_pont(c: Option<&Catalogue>, genre: u16) -> bool {
    c.and_then(|c| c.navires().get(usize::from(genre))).is_some_and(|t| t.pont.is_some())
}

/// Hélicoptères choisis qui vident un navire à pont d'envol de ses formations à pied (héliportage, G-06) ; pas ceux qui
/// ont une charge sous élingue.
pub fn heliporteurs(sel: &Selection, aeronefs: &[AeronefVue], c: Option<&Catalogue>) -> Vec<u32> {
    let capable = |a: &&AeronefVue| {
        let t = c.and_then(|c| c.aeronefs().get(usize::from(a.genre)));
        sel.0.contains(&a.numero) && a.charge.is_none() && t.is_some_and(|t| t.heliportage.is_some())
    };
    aeronefs.iter().filter(capable).map(|a| a.numero).collect()
}

/// Le navire sur le pont duquel sont posés tous les hélicoptères `helicos` : c'est lui qu'ils vident.
pub fn navire_sous(helicos: &[u32], aeronefs: &[AeronefVue]) -> Option<u32> {
    let mut navires = helicos.iter().map(|n| {
        let a = aeronefs.iter().find(|a| a.numero == *n)?;
        a.pont.filter(|_| a.phase == PhaseVol::Pose)
    });
    let premier = navires.next()??;
    navires.all(|n| n == Some(premier)).then_some(premier)
}

/// Le seul navire choisi qu'on puisse vider, sans engin de débarquement choisi avec lui : la
/// navette se commande aussi depuis lui.
pub fn porteur(sel: &Selection, navires: &[NavireVue], c: Option<&Catalogue>) -> Option<u32> {
    let mut choisis = navires.iter().filter(|n| sel.0.contains(&n.numero));
    let (n, autre) = (choisis.next()?, choisis.next());
    (autre.is_none() && !embarcation(c, n.genre) && a_debarquer(n)).then_some(n.numero)
}

/// Qui vide le navire `navire` quand on n'a choisi aucun engin : lui-même, s'il en porte (il les
/// met à l'eau et chacun fait la navette), les engins qui le vident déjà, et ceux qui attendent
/// près de lui, plus près que de tout autre navire. Croissants.
pub fn engins_de(navire: u32, navires: &[NavireVue], c: Option<&Catalogue>) -> Vec<u32> {
    let Some(porteur) = navires.iter().find(|n| n.numero == navire) else { return Vec::new() };
    let grands = || navires.iter().filter(|n| !embarcation(c, n.genre));
    let libre = |n: &NavireVue| {
        let d = n.pos.distance(porteur.pos);
        n.navette.is_none()
            && n.but.is_none()
            && n.patrouille.is_none()
            && d <= PORTEE_ENGINS
            && grands().all(|g| g.numero == navire || g.pos.distance(n.pos) > d)
    };
    let mut v: Vec<u32> = navires
        .iter()
        .filter(|n| embarcation(c, n.genre) && (n.navette.is_some_and(|x| x.navire == navire) || libre(n)))
        .map(|n| n.numero)
        .collect();
    if porteur.embarcations > 0 {
        v.push(navire);
    }
    v.sort_unstable();
    v
}

/// Qui passe entre le navire `navire` et la terre : les engins choisis, et les hélicoptères choisis s'il a un pont
/// d'envol ; à défaut des uns et des autres, ses engins ([`engins_de`]).
pub fn passeurs(
    navire: u32,
    sel: &Selection,
    (navires, aeronefs): (&[NavireVue], &[AeronefVue]),
    c: Option<&Catalogue>,
) -> (Vec<u32>, Vec<u32>) {
    let pont = navires.iter().any(|n| n.numero == navire && a_un_pont(c, n.genre));
    let helicos = if pont { heliporteurs(sel, aeronefs, c) } else { Vec::new() };
    let choisis = engins(sel, navires, c);
    if choisis.is_empty() && helicos.is_empty() {
        return (engins_de(navire, navires, c), helicos);
    }
    (choisis, helicos)
}

/// Qui reprend des stocks à terre (G-06), et le navire dont il remplit les cales : un navire choisi envoie ses engins
/// ([`engins_de`]) ; des engins choisis vont à celui qu'ils servent déjà, sinon au plus proche du premier. `None` : la
/// sélection n'est pas faite que d'eux, ou personne ne peut y aller.
pub fn reprise(sel: &Selection, navires: &[NavireVue], c: Option<&Catalogue>) -> Option<(u32, Vec<u32>)> {
    let cales = |n: &&NavireVue| {
        let t = c.and_then(|c| c.navires().get(usize::from(n.genre)));
        t.is_some_and(|t| !t.embarcation && t.charge > 0.0)
    };
    let choisis: Vec<&NavireVue> = navires.iter().filter(|n| sel.0.contains(&n.numero)).collect();
    let engins = engins(sel, navires, c);
    if choisis.len() != sel.0.len() || choisis.len() > engins.len() + 1 {
        return None;
    }
    let navire = match choisis.iter().find(|n| !engins.contains(&n.numero)) {
        Some(n) => Some(*n).filter(cales)?,
        None => {
            let premier = choisis.first()?;
            let sien = premier.navette.and_then(|x| navires.iter().find(|n| n.numero == x.navire)).filter(cales);
            let distance = |n: &NavireVue| n.pos.distance(premier.pos);
            let ordre =
                |a: &&NavireVue, b: &&NavireVue| distance(a).total_cmp(&distance(b)).then(a.numero.cmp(&b.numero));
            sien.or_else(|| navires.iter().filter(cales).min_by(ordre))?
        }
    };
    let engins = if engins.is_empty() { engins_de(navire.numero, navires, c) } else { engins };
    (!engins.is_empty()).then_some((navire.numero, engins))
}

/// Navire sous le point `p` qu'une navette peut vider : le plus proche parmi ceux qui ne sont
/// pas des engins de débarquement, à moins de la moitié de sa longueur ou de `rayon`.
pub fn navire_a_vider(p: Pos, navires: &[NavireVue], c: Option<&Catalogue>, rayon: f32) -> Option<u32> {
    navires
        .iter()
        .filter(|n| !embarcation(c, n.genre))
        .map(|n| (n.pos.distance(p), n))
        .filter(|(d, n)| *d <= crate::selection::rayon_navire(c, n.genre).max(rayon))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.numero.cmp(&b.1.numero)))
        .map(|(_, n)| n.numero)
}

/// Ordre en cours de navires choisis : la route du plus long à arriver. Le point affiché est
/// celui du premier ; une navette n'a pas d'autre ordre que son étape, sur sa carte.
pub fn ordre_des_navires(
    sel: &Selection,
    navires: &[beta1_common::protocol::NavireVue],
    c: Option<&Catalogue>,
    itineraires: &BTreeMap<u32, ItineraireRecu>,
) -> Option<OrdreEnCours> {
    let choisis: Vec<&beta1_common::protocol::NavireVue> =
        navires.iter().filter(|n| sel.0.contains(&n.numero)).collect();
    if let Some(p) = choisis.first()?.patrouille
        && choisis.iter().all(|n| n.patrouille.is_some_and(|q| q.forme == p.forme))
    {
        return Some(OrdreEnCours::Patrouiller { forme: p.forme, rayon: p.rayon });
    }
    let en_route: Vec<_> = choisis.iter().copied().filter(|n| n.but.is_some()).collect();
    let Some((premier, but)) = en_route.first().and_then(|n| Some((*n, n.but?))) else {
        return choisis.iter().all(|n| n.navette.is_none()).then_some(OrdreEnCours::Tenir);
    };
    let route = crate::itineraires::route_des_navires(&en_route, itineraires);
    if let Route::Reelle(r) = &route {
        return Some(OrdreEnCours::Rejoindre { but, distance: r.distance, secondes: r.secondes, route });
    }
    let distance = premier.pos.distance(but);
    let vitesse = c.and_then(|c| c.navires().get(usize::from(premier.genre))).map(|t| t.vitesse);
    let secondes = vitesse.filter(|v| *v > 0.0).map(|v| distance / v);
    Some(OrdreEnCours::Rejoindre { but, distance, secondes, route })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{BREST, avec_navires, n, sel};
    use super::*;
    use beta1_common::protocol::{EtatItineraire, PointItineraire};

    #[test]
    fn helicopteres_qui_vident_un_navire() {
        use super::super::tests::{avec_heliportage, contenu};
        use crate::commandement::{Ordre, possible};
        use crate::selection::tests::nh90;
        let c = avec_heliportage(true);
        let pose = |numero, pont| AeronefVue { pont, ..nh90(numero, [0.0, 0.0], PhaseVol::Pose) };
        let aeronefs = [pose(20, Some(11)), pose(21, Some(11)), pose(22, Some(12)), pose(23, None)];
        assert_eq!(heliporteurs(&sel(&[20, 21, 9]), &aeronefs, Some(&c)), vec![20, 21]);
        assert_eq!(possible(Ordre::Transborder, &sel(&[20]), &[], &aeronefs, Some(&c)), Ok(()));
        // Tous sur le même pont : ce navire, sans avoir à le désigner.
        assert_eq!(navire_sous(&[20, 21], &aeronefs), Some(11));
        assert_eq!(navire_sous(&[20, 22], &aeronefs), None, "deux navires");
        assert_eq!(navire_sous(&[20, 23], &aeronefs), None, "l'un est à terre");
        assert_eq!(navire_sous(&[], &aeronefs), None);
        let en_route = [AeronefVue { phase: PhaseVol::Croisiere, ..aeronefs[0] }];
        assert_eq!(navire_sous(&[20], &en_route), None, "encore en vol vers lui");
        // Un véhicule sous l'élingue, ou un type sans héliportage : pas de navette.
        let charge = [AeronefVue { charge: Some(5), ..aeronefs[0] }];
        assert!(heliporteurs(&sel(&[20]), &charge, Some(&c)).is_empty());
        let sans = Catalogue::new(contenu()).unwrap();
        assert!(possible(Ordre::Transborder, &sel(&[20]), &[], &aeronefs, Some(&sans)).is_err());
        assert!(a_un_pont(Some(&c), 1) && !a_un_pont(Some(&c), 0));
    }

    #[test]
    fn cartes_des_navires() {
        use beta1_common::protocol::{EtapeNavette, NavetteVue, NavireVue, SensNavette};
        let n = |numero, genre, echoue, unites, embarcations| NavireVue {
            numero,
            genre,
            pos: Pos::new(141, 6829, 0.0, 0.0),
            cap: 0,
            echoue,
            but: None,
            patrouille: None,
            unites,
            embarcations,
            tonnes: 0,
            rang: numero as u16 - 1,
            navette: None,
            colons: 0,
            convoi: None,
            perte: 0,
        };
        let t = Textes::default();
        let noms = |rang: u16| Some(if rang == 0 { "Tonnerre" } else { "" }.to_owned());
        let mut navires = [n(1, 0, false, 0, 2), n(2, 1, false, 11, 0), n(3, 1, true, 2, 0), n(4, 1, false, 0, 0)];
        navires[0].tonnes = 1254;
        let k = cartes_navires(&sel(&[1, 2, 3]), navires.iter().map(Bord::from), None, &t, noms);
        assert_eq!(k.len(), 2);
        assert_eq!((k[0].nombre, k[0].etat.clone(), k[0].symbole), (1, Etat::Vol("à flot"), Symbole::Navire));
        assert_eq!(k[0].nom, "Tonnerre (navire 0)");
        let cargaison = vec![Ligne::simple("Embarcations", "2"), Ligne::stocks("Stocks", "1\u{202f}254 t")];
        assert_eq!(k[0].cargaison, Some(cargaison));
        // Deux EDA-R choisies (la quatrième ne l'est pas) : l'échouée l'emporte, leurs unités s'ajoutent.
        assert_eq!((k[1].nombre, k[1].etat.clone(), k[1].passagers), (2, Etat::Vol("échoué"), Some(13)));
        assert_eq!((k[1].numeros.clone(), k[1].nom.as_str(), &k[1].cargaison), (vec![2, 3], "navire 1", &None));
        // Une navette l'emporte sur l'échouage.
        navires[1].navette = Some(NavetteVue { navire: 1, etape: EtapeNavette::AuNavire, sens: SensNavette::Debarque });
        let k = cartes_navires(&sel(&[2, 3]), navires.iter().map(Bord::from), None, &t, noms);
        assert_eq!(k[0].etat, Etat::Vol("navette : charge"));
        // En haute mer (G-01) : son nom, et tout ce qu'il a à bord.
        let traversee = TraverseeVue { colons: 2_400, ..crate::haute_mer::tests::traversee(1, true) };
        let k = cartes_navires(&sel(&[1]), [Bord::from(&traversee)], None, &t, noms);
        assert_eq!((k[0].nom.as_str(), k[0].etat.clone()), ("Tonnerre (navire 0)", Etat::Vol("en haute mer")));
        let a_bord = k[0].cargaison.iter().flatten().map(|x| x.quantite.clone()).collect::<Vec<_>>();
        assert_eq!(a_bord, ["2", "1\u{202f}254 t", "2\u{202f}400"]);
        // Ce qu'il va y faire des colons (A-15).
        let retour = Bord::from(&TraverseeVue { convoi: Some(EtapeConvoi::VersPort), ..traversee });
        assert_eq!(retour.etat, "en haute mer, va débarquer ses colons");
    }

    #[test]
    fn qui_vide_un_navire() {
        use beta1_common::protocol::{EtapeNavette, NavetteVue, SensNavette};
        let c = avec_navires();
        let c = Some(&c);
        let plein = |n: NavireVue| NavireVue { unites: 87, ..n };
        // Deux PHA à un kilomètre l'un de l'autre, leurs engins à l'eau près d'eux.
        let mut navires =
            vec![plein(n(1, 1, 0.0)), plein(n(2, 1, 1000.0)), n(3, 0, 150.0), n(4, 0, 900.0), n(5, 0, -300.0)];
        assert_eq!(engins_de(1, &navires, c), vec![3, 5], "chacun les siens");
        assert_eq!(engins_de(2, &navires, c), vec![4]);
        // Un engin qui vide déjà l'autre, ou qu'on a envoyé ailleurs, n'est pas pris.
        navires[2].navette =
            Some(NavetteVue { navire: 2, etape: EtapeNavette::VersPlage, sens: SensNavette::Debarque });
        navires[4].but = Some(BREST);
        assert_eq!(engins_de(1, &navires, c), Vec::<u32>::new());
        assert_eq!(engins_de(2, &navires, c), vec![3, 4], "le sien continue");
        // Il en porte à son radier : l'ordre lui est donné aussi.
        navires[0].embarcations = 2;
        assert_eq!(engins_de(1, &navires, c), vec![1]);
        // Le navire à vider choisi seul ; avec un engin, c'est l'engin qu'on commande.
        assert_eq!(porteur(&sel(&[1]), &navires, c), Some(1));
        assert_eq!(porteur(&sel(&[1, 3]), &navires, c), None);
        assert_eq!(porteur(&sel(&[3]), &navires, c), None);
        navires[0].unites = 0;
        assert_eq!(porteur(&sel(&[1]), &navires, c), None, "plus rien à débarquer");
    }

    #[test]
    fn navire_a_vider_et_engins() {
        let c = avec_navires();
        let navires = [n(1, 0, 0.0), n(2, 1, 60.0), n(3, 1, 500.0)];
        assert_eq!(engins(&sel(&[1, 2]), &navires, Some(&c)), vec![1]);
        // Un clic choisit la coque sous la souris, même contre celle d'un navire plus grand.
        let bord = [n(1, 0, 0.0), n(2, 1, 0.0)];
        let bord = [bord[0], beta1_common::protocol::NavireVue { pos: BREST.offset([0.0, 14.0]), ..bord[1] }];
        let mut s = Selection::default();
        let cibles = crate::selection::cibles_navires(&bord, Some(&c), |_| None);
        s.cliquer(&cibles, BREST, 1.5, false);
        assert!(s.0.contains(&1) && s.0.len() == 1);
        s.cliquer(&cibles, BREST.offset([80.0, 14.0]), 1.5, false);
        assert!(s.0.contains(&2) && s.0.len() == 1);
        s.cliquer(&cibles, BREST.offset([0.0, 60.0]), 1.5, false);
        assert!(s.0.is_empty(), "au large de la coque : rien");
        // Un clic sur l'engin rangé contre le ferry désigne le ferry ; au large, rien.
        assert_eq!(navire_a_vider(BREST, &navires, Some(&c), 1.5), Some(2));
        assert_eq!(navire_a_vider(BREST.offset([420.0, 0.0]), &navires, Some(&c), 1.5), Some(3));
        assert_eq!(navire_a_vider(BREST.offset([280.0, 0.0]), &navires, Some(&c), 1.5), None);
    }

    #[test]
    fn qui_reprend_des_stocks() {
        use beta1_common::protocol::{EtapeNavette, NavetteVue, SensNavette};
        let c = super::super::tests::avec_cales();
        let c = Some(&c);
        // Deux navires qui ont des cales, chacun un engin à l'eau près de lui.
        let mut navires = vec![n(1, 1, 0.0), n(2, 1, 1000.0), n(3, 0, 150.0), n(4, 0, 900.0)];
        // Un navire choisi envoie ses engins ; un engin choisi va au plus proche.
        assert_eq!(reprise(&sel(&[1]), &navires, c), Some((1, vec![3])));
        assert_eq!(reprise(&sel(&[4]), &navires, c), Some((2, vec![4])));
        assert_eq!(reprise(&sel(&[1, 3, 4]), &navires, c), Some((1, vec![3, 4])), "ceux qu'on a choisis");
        // Un engin en navette garde son navire.
        navires[2].navette =
            Some(NavetteVue { navire: 2, etape: EtapeNavette::VersPlage, sens: SensNavette::Debarque });
        assert_eq!(reprise(&sel(&[3]), &navires, c), Some((2, vec![3])));
        assert_eq!(reprise(&sel(&[1]), &navires, c), None, "plus d'engin libre près de lui");
        // Deux navires, d'autres qu'eux dans la sélection, ou un navire sans cales : rien.
        assert_eq!(reprise(&sel(&[1, 2]), &navires, c), None);
        assert_eq!(reprise(&sel(&[4, 50]), &navires, c), None);
        assert_eq!(reprise(&sel(&[2]), &navires, Some(&avec_navires())), None);
    }

    #[test]
    fn route_d_un_navire() {
        use beta1_common::protocol::{EtapeNavette, NavetteVue, NavireVue, SensNavette};
        let n = |numero, x, but| NavireVue {
            numero,
            genre: 0,
            pos: BREST.offset([x, 0.0]),
            cap: 0,
            echoue: false,
            but,
            patrouille: None,
            unites: 0,
            embarcations: 0,
            tonnes: 0,
            rang: 0,
            navette: None,
            colons: 0,
            convoi: None,
            perte: 0,
        };
        let but = BREST.offset([0.0, 6_000.0]);
        let mut navires = [n(1, 0.0, Some(but)), n(2, 500.0, Some(but.offset([500.0, 0.0]))), n(3, 0.0, None)];
        let mut its = BTreeMap::new();
        let ordre = |s: &[u32], navires: &[NavireVue], its: &BTreeMap<u32, ItineraireRecu>| {
            ordre_des_navires(&sel(s), navires, None, its)
        };
        assert_eq!(ordre(&[3], &navires, &its), Some(OrdreEnCours::Tenir));
        assert_eq!(ordre(&[9], &navires, &its), None);
        // Sans route connue, à vol d'oiseau ; puis celle du plus long à arriver, par le détour.
        assert!(
            matches!(ordre(&[1], &navires, &its), Some(OrdreEnCours::Rejoindre { distance, route: Route::Droite, .. }) if (distance - 6_000.0).abs() < 1.0)
        );
        let pret = |depart: Pos, points: Vec<Pos>| ItineraireRecu {
            etat: EtatItineraire::Pret,
            depart,
            points: points.into_iter().map(|p| PointItineraire::new(p, 10.0)).collect(),
            suite: Default::default(),
        };
        its.insert(1, pret(navires[0].pos, vec![BREST.offset([8_000.0, 0.0]), but]));
        its.insert(2, pret(navires[1].pos, vec![but]));
        let Some(OrdreEnCours::Rejoindre { distance, secondes, .. }) = ordre(&[1, 2, 3], &navires, &its) else {
            panic!()
        };
        assert!((distance - 18_000.0).abs() < 5.0 && secondes.is_some_and(|s| (s - 1_800.0).abs() < 5.0));
        its.insert(
            2,
            ItineraireRecu { etat: EtatItineraire::Echec, depart: BREST, points: vec![], suite: Default::default() },
        );
        assert!(matches!(ordre(&[1, 2], &navires, &its), Some(OrdreEnCours::Rejoindre { route: Route::Aucune, .. })));
        // Une navette à quai dit ce qu'elle fait sur sa carte, pas ici.
        navires[2].navette = Some(NavetteVue { navire: 1, etape: EtapeNavette::AuNavire, sens: SensNavette::Debarque });
        assert_eq!(ordre(&[3], &navires, &its), None);
    }

    #[test]
    fn formations_a_bord_d_un_navire() {
        use beta1_common::protocol::{Echelon, FormationVue, Plages};
        let f = |numero, parent: Option<u32>, navire| FormationVue {
            numero,
            modele: None,
            echelon: if parent.is_some() { Echelon::Compagnie } else { Echelon::Regiment },
            parent,
            ordinal: numero as u8 + 1,
            regiment: None,
            membres: Plages::default(),
            consigne: 0,
            but: None,
            propre: false,
            dissoute: false,
            navire,
        };
        let mut o = crate::organigramme::Organigramme::default();
        // Deux régiments sur le navire 50 ; une compagnie du premier déjà sur l'engin 70.
        o.recevoir(vec![f(0, None, Some(50)), f(1, Some(0), Some(70)), f(2, Some(0), Some(50)), f(3, None, Some(50))]);
        let t = Textes::default();
        let a_bord = |s: &[u32], max| formations_a_bord(&sel(s), &o, None, &t, max);
        assert_eq!(a_bord(&[50], 8).as_deref(), Some("1er régiment, 4e régiment"));
        assert_eq!(a_bord(&[50], 1).as_deref(), Some("1er régiment, et 1 autre"));
        assert_eq!(a_bord(&[70], 8).as_deref(), Some("2e compagnie, 1er régiment"));
        assert_eq!(a_bord(&[60], 8), None);
    }
}
