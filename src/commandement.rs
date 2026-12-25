//! Affichage Commandement (logique pure, testée en natif) : cartes de la
//! sélection par type, ordre en cours, ordres possibles et pourquoi un ordre
//! ne l'est pas, symboles APP-6 simplifiés rendus en pixels.
//!
//! Le panneau se lit comme un `kubectl get` groupé : une ligne (ici une
//! carte) par type d'unité, avec le compte et l'état agrégé ; le détail par
//! unité ne sert qu'à l'état (mordue, en marche).

use std::collections::BTreeMap;

use beta1_common::catalogue::{Catalogue, IdRessource};
use beta1_common::geo::Pos;
use beta1_common::protocol::{
    AeronefVue, CargaisonVue, DepotVue, Destination, EmballeVue, Forme, MunitionVue, NavireVue, PhaseVol,
    TICKS_PER_SECOND, U_EN_MARCHE, U_MORDUE, UniteVue,
};

use crate::itineraires::{ItineraireRecu, Route};
use crate::nombres::{milliers, quantite};
use crate::selection::{Selection, phase};
use crate::symboles::Symbole;
use crate::textes::Textes;

/// Distance (m) au-delà de laquelle un véhicule n'est pas proposé pour embarquer.
pub const PORTEE_EMBARQUER: f32 = 500.0;
/// Munitions basses (%) : sous ce seuil, la jauge passe en cuivre (provisoire, commun à toutes les armes).
pub const MUNITIONS_BASSES: u8 = 40;

/// État agrégé d'une carte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Etat {
    /// Tous à l'arrêt.
    Arret,
    /// Au moins un en marche.
    EnMarche,
    /// Aéronef : sa phase de vol.
    Vol(&'static str),
    /// Munition en vol : secondes avant l'impact (la plus proche de la carte).
    Impact(u32),
}

/// Une carte du panneau de sélection : un type d'unité choisi.
#[derive(Debug, Clone, PartialEq)]
pub struct Carte {
    /// Clé de tri : soldats, puis véhicules, puis aéronefs, par type.
    pub cle: (u8, u16),
    /// Nom du type (catalogue).
    pub nom: String,
    pub symbole: Symbole,
    /// Unités de ce type dans la sélection.
    pub nombre: usize,
    /// Mordues parmi elles.
    pub mordues: usize,
    pub etat: Etat,
    /// Mordue ou non, par unité (petits carrés), dans l'ordre des numéros.
    pub membres: Vec<bool>,
    /// Carburant moyen (%), pour un véhicule ou un aéronef.
    pub carburant: Option<u8>,
    /// Passagers à bord, pour un véhicule ou un aéronef.
    pub passagers: Option<u32>,
    /// Véhicules immobilisés, détruits par le souffle d'une explosion (G-05).
    pub avaries: [usize; 2],
    /// Numéros des unités de la carte (clic : ne garder qu'elles).
    pub numeros: Vec<u32>,
    /// Munitions moyennes (%) par arme : (nom de l'arme, pourcentage).
    pub armes: Vec<(String, u8)>,
    /// Cargaison des véhicules à fret de la carte, totale par ressource : (nom, quantité) ;
    /// `None` : pas de véhicule à fret (ou cargaison pas encore reçue) ; vide : rien à bord.
    pub cargaison: Option<Vec<(String, String)>>,
    /// Membres entrés dans un bâtiment et zombies entrés avec eux (B-02) ; `None` : aucun dedans.
    pub abri: Option<(usize, u32)>,
}

impl Carte {
    /// Sa ligne de détail : carburant, passagers, véhicules immobilisés et détruits par le souffle
    /// d'une explosion (G-05) ; `None` sans rien à dire.
    pub fn detail(&self) -> Option<String> {
        let mut d = Vec::new();
        if let Some(cb) = self.carburant {
            d.push(format!("carburant {cb} %"));
        }
        if let Some(pa) = self.passagers {
            d.push(format!("{pa} à bord"));
        }
        match self.avaries {
            [0, 0] => {}
            [i, 0] => d.push(format!("{i} immobilisé{}", if i > 1 { "s" } else { "" })),
            [i, n] => d.push(format!("{i} immobilisé(s), {n} détruit(s)")),
        }
        (!d.is_empty()).then(|| d.join(" · "))
    }
}

/// Cartes des navires choisis, par type : état, unités à bord ; leurs embarcations et leurs
/// stocks à bord en cargaison. `noms` : le nom de chaque navire du scénario, par rang ; un
/// navire choisi seul de son type porte le sien (« Tonnerre (PHA) »).
pub fn cartes_navires(
    sel: &Selection,
    navires: &[beta1_common::protocol::NavireVue],
    c: Option<&Catalogue>,
    textes: &Textes,
    nom_propre: impl Fn(u16) -> Option<String>,
) -> Vec<Carte> {
    let mut par: BTreeMap<u16, (Carte, u32, u32, u16)> = BTreeMap::new();
    for n in navires.iter().filter(|n| sel.0.contains(&n.numero)) {
        let (carte, embarcations, tonnes, _) = par.entry(n.genre).or_insert_with(|| {
            let carte = Carte {
                cle: (3, n.genre),
                nom: c.map_or_else(|| format!("navire {}", n.genre), |c| textes.nom_navire(c, n.genre)),
                symbole: Symbole::Navire,
                nombre: 0,
                mordues: 0,
                etat: Etat::Arret,
                membres: Vec::new(),
                carburant: None,
                passagers: None,
                avaries: [0; 2],
                numeros: Vec::new(),
                armes: Vec::new(),
                cargaison: None,
                abri: None,
            };
            (carte, 0, 0, n.rang)
        });
        carte.nombre += 1;
        carte.membres.push(false);
        carte.numeros.push(n.numero);
        let etat = crate::selection::marche_navire(n);
        // Le plus remarquable l'emporte : en navette, puis échoué, puis en route, puis à flot.
        let rang = |e: &Etat| match e {
            Etat::Vol(x) if x.starts_with("navette") => 4,
            Etat::Vol("échoué") => 3,
            Etat::Vol("en route") => 2,
            Etat::Vol(_) => 1,
            _ => 0,
        };
        if rang(&Etat::Vol(etat)) > rang(&carte.etat) {
            carte.etat = Etat::Vol(etat);
        }
        *carte.passagers.get_or_insert(0) += u32::from(n.unites);
        *embarcations += u32::from(n.embarcations);
        *tonnes = tonnes.saturating_add(n.tonnes);
    }
    par.into_values()
        .map(|(mut carte, embarcations, tonnes, rang)| {
            let mut a_bord = Vec::new();
            if embarcations > 0 {
                a_bord.push(("Embarcations".to_owned(), embarcations.to_string()));
            }
            if tonnes > 0 {
                a_bord.push(("Stocks".to_owned(), format!("{} t", milliers(u64::from(tonnes)))));
            }
            carte.cargaison = (!a_bord.is_empty()).then_some(a_bord);
            if let (1, Some(nom)) = (carte.nombre, nom_propre(rang).filter(|n| !n.is_empty())) {
                carte.nom = format!("{nom} ({})", carte.nom);
            }
            carte
        })
        .collect()
}

/// Soute d'aviation d'un navire choisi seul, ressource par ressource, pour sa carte.
pub fn soute_aviation(
    numeros: &[u32],
    soutes: &[DepotVue],
    c: Option<&Catalogue>,
    textes: &Textes,
) -> Vec<(String, String)> {
    let [numero] = numeros else { return Vec::new() };
    let Some(d) = soutes.iter().find(|d| d.navire == Some(*numero)) else { return Vec::new() };
    d.stocks
        .iter()
        .map(|&(r, q)| {
            let id = IdRessource(r);
            let nom = c.map_or_else(|| format!("ressource {r}"), |c| textes.nom_ressource(c, id));
            (format!("Pont : {nom}"), quantite(q, c.and_then(|c| c.ressource(id)).map(|t| t.unite)))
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

/// Rayon d'une zone à bâtir, à approvisionner ou à décontaminer (m) : celui du serveur.
pub const RAYON_ZONE: f32 = 60.0;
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

/// Cartes des unités choisies de loin (`lointaines`, sur la carte ou le globe), connues
/// par leur seule position : par sorte et par type, « hors de vue ».
pub fn cartes_lointaines(
    lointaines: &[u32],
    positions: &[beta1_common::protocol::PositionVue],
    c: Option<&Catalogue>,
    textes: &Textes,
) -> Vec<Carte> {
    use beta1_common::protocol::Sorte;
    let mut par: BTreeMap<(u8, u16), Carte> = BTreeMap::new();
    for p in positions.iter().filter(|p| lointaines.binary_search(&p.numero).is_ok()) {
        let cle = (4 + p.sorte as u8, p.genre);
        let nom = match (p.sorte, c) {
            (Sorte::Unite, Some(c)) => textes.nom_unite(c, p.genre),
            (Sorte::Aeronef, Some(c)) => textes.nom_aeronef(c, p.genre),
            (Sorte::Navire, Some(c)) => textes.nom_navire(c, p.genre),
            (_, None) => format!("unité {}", p.genre),
        };
        let carte = par.entry(cle).or_insert_with(|| Carte {
            cle,
            nom,
            symbole: crate::positions::symbole(c, p),
            nombre: 0,
            mordues: 0,
            etat: Etat::Vol("hors de vue"),
            membres: Vec::new(),
            carburant: None,
            passagers: None,
            avaries: [0; 2],
            numeros: Vec::new(),
            armes: Vec::new(),
            cargaison: None,
            abri: None,
        });
        carte.nombre += 1;
        carte.membres.push(false);
        carte.numeros.push(p.numero);
    }
    par.into_values()
        .map(|mut k| {
            k.numeros.sort_unstable();
            k
        })
        .collect()
}

/// Cartes de la sélection, triées : soldats, véhicules, aéronefs.
pub fn cartes(
    sel: &Selection,
    unites: &[UniteVue],
    aeronefs: &[AeronefVue],
    c: Option<&Catalogue>,
    textes: &Textes,
) -> Vec<Carte> {
    let mut par: BTreeMap<(u8, u16), Carte> = BTreeMap::new();
    let mut munitions: BTreeMap<(u8, u16), Vec<(String, u8)>> = BTreeMap::new();
    for u in unites.iter().filter(|u| sel.0.contains(&u.numero)) {
        let cle = (u8::from(u.vehicule.is_some()), u.genre);
        let carte = par.entry(cle).or_insert_with(|| Carte {
            cle,
            nom: c.map_or_else(|| format!("unité {}", u.genre), |c| textes.nom_unite(c, u.genre)),
            symbole: c.map_or(Symbole::Infanterie, |c| Symbole::unite(c, u.genre)),
            nombre: 0,
            mordues: 0,
            etat: Etat::Arret,
            membres: Vec::new(),
            carburant: None,
            passagers: None,
            avaries: [0; 2],
            numeros: Vec::new(),
            armes: Vec::new(),
            cargaison: None,
            abri: None,
        });
        let mordue = u.drapeaux & U_MORDUE != 0;
        carte.nombre += 1;
        carte.mordues += usize::from(mordue);
        carte.membres.push(mordue);
        carte.numeros.push(u.numero);
        if u.drapeaux & U_EN_MARCHE != 0 {
            carte.etat = Etat::EnMarche;
        }
        if let Some(e) = u.vehicule {
            carte.carburant = Some(moyenne(carte.carburant, carte.nombre, pourcent(e.carburant)));
            *carte.passagers.get_or_insert(0) += u32::from(e.passagers);
            if e.perte == u8::MAX {
                carte.avaries[1] += 1;
            } else if e.perte >= beta1_common::catalogue::IMMOBILISE {
                carte.avaries[0] += 1;
            }
        }
        // Munitions de chaque arme du type (canon, coaxiale, tourelleau…).
        for (k, m) in u.munitions.iter().enumerate() {
            if let (Some(m), Some(nom)) = (m, c.and_then(|c| nom_arme(c, textes, u.genre, k))) {
                munitions.entry(cle).or_default().push((nom, pourcent(*m)));
            }
        }
    }
    for a in aeronefs.iter().filter(|a| sel.0.contains(&a.numero)) {
        let cle = (2, a.genre);
        let etat = crate::selection::etat_aeronef(a, crate::selection::avion(c, a.genre));
        let carte = par.entry(cle).or_insert_with(|| Carte {
            cle,
            nom: c.map_or_else(|| format!("aéronef {}", a.genre), |c| textes.nom_aeronef(c, a.genre)),
            symbole: c.map_or(Symbole::Helicoptere, |c| Symbole::aeronef(c, a.genre)),
            nombre: 0,
            mordues: 0,
            etat: Etat::Vol(etat),
            membres: Vec::new(),
            carburant: None,
            passagers: None,
            avaries: [0; 2],
            numeros: Vec::new(),
            armes: Vec::new(),
            cargaison: None,
            abri: None,
        });
        carte.nombre += 1;
        carte.membres.push(false);
        carte.numeros.push(a.numero);
        if a.patrouille.is_some() && a.phase != PhaseVol::Pose {
            carte.etat = Etat::Vol("en patrouille");
        } else if a.phase != PhaseVol::Pose || etat != phase(a.phase) {
            carte.etat = Etat::Vol(etat);
        }
        carte.carburant = Some(moyenne(carte.carburant, carte.nombre, pourcent(a.carburant)));
        *carte.passagers.get_or_insert(0) += u32::from(a.passagers);
        // Ses armes de bord, toutes ensemble : le serveur n'en dit qu'une part de la dotation.
        let arme = c.and_then(|c| {
            let id = c.aeronefs().get(usize::from(a.genre))?.armes.first()?.dotation.arme;
            c.armes().get(usize::from(id.0)).map(|t| textes.texte(&format!("arme-{}", t.id)))
        });
        if let Some(nom) = arme {
            munitions.entry(cle).or_default().push((nom, pourcent(a.munitions)));
        }
    }
    for (cle, liste) in munitions {
        if let Some(carte) = par.get_mut(&cle) {
            carte.armes = moyennes_par_arme(&liste);
        }
    }
    par.into_values().collect()
}

/// Membres de `numeros` entrés dans un bâtiment, et zombies entrés dans leurs bâtiments
/// (B-02) ; `None` si aucun n'est dedans.
pub fn abri(numeros: &[u32], batiments: &[beta1_common::protocol::BatimentVue]) -> Option<(usize, u32)> {
    let mut dedans = 0;
    let mut zombies = 0;
    for b in batiments {
        let n = b.occupants.iter().filter(|o| numeros.contains(o)).count();
        if n > 0 {
            dedans += n;
            zombies += b.zombies;
        }
    }
    (dedans > 0).then_some((dedans, zombies))
}

/// Cartes des munitions en vol : celles qui sont choisies, et celles que tirent les
/// aéronefs choisis (on suit ainsi une bombe sans avoir à cliquer sur un point qui
/// file à 250 m/s). Une carte par type de bombe ; un clic sur elle la fait suivre.
pub fn cartes_munitions(
    sel: &Selection,
    munitions: &[MunitionVue],
    c: Option<&Catalogue>,
    textes: &Textes,
) -> Vec<Carte> {
    let mut par: BTreeMap<(u8, u16), Carte> = BTreeMap::new();
    for m in munitions.iter().filter(|m| sel.0.contains(&m.numero) || sel.0.contains(&m.tireur)) {
        let cle = (3, m.bombe);
        let secondes = u32::from(m.reste).div_ceil(TICKS_PER_SECOND);
        let carte = par.entry(cle).or_insert_with(|| Carte {
            cle,
            nom: c.map_or_else(|| format!("bombe {}", m.bombe), |c| textes.nom_bombe(c, m.bombe)),
            symbole: Symbole::Munition,
            nombre: 0,
            mordues: 0,
            etat: Etat::Impact(secondes),
            membres: Vec::new(),
            carburant: None,
            passagers: None,
            avaries: [0; 2],
            numeros: Vec::new(),
            armes: Vec::new(),
            cargaison: None,
            abri: None,
        });
        carte.nombre += 1;
        carte.membres.push(false);
        carte.numeros.push(m.numero);
        if let Etat::Impact(s) = &mut carte.etat {
            *s = (*s).min(secondes);
        }
    }
    par.into_values().collect()
}

/// Nom de l'arme de rang `k` d'un type d'unité (texte du catalogue), s'il en a une.
fn nom_arme(c: &Catalogue, textes: &Textes, genre: u16, k: usize) -> Option<String> {
    let id = c.unites().get(usize::from(genre))?.armes.get(k)?.arme;
    let arme = c.armes().get(usize::from(id.0))?;
    Some(textes.texte(&format!("arme-{}", arme.id)))
}

/// Moyenne des pourcentages par nom d'arme, dans l'ordre des noms.
fn moyennes_par_arme(liste: &[(String, u8)]) -> Vec<(String, u8)> {
    let mut m: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    for (nom, p) in liste {
        let e = m.entry(nom).or_default();
        e.0 += u32::from(*p);
        e.1 += 1;
    }
    m.into_iter().map(|(n, (s, k))| (n.to_owned(), ((s as f32 / k as f32).round()) as u8)).collect()
}

/// Munitions de toute la sélection, par arme : moyenne pondérée par le nombre d'unités.
pub fn munitions(cartes: &[Carte]) -> Vec<(String, u8)> {
    let liste: Vec<(String, u8)> = cartes
        .iter()
        .flat_map(|k| k.armes.iter().flat_map(move |(n, p)| std::iter::repeat_n((n.clone(), *p), k.nombre)))
        .collect();
    moyennes_par_arme(&liste)
}

fn pourcent(x: u8) -> u8 {
    (f32::from(x) / 255.0 * 100.0).round() as u8
}

/// Moyenne courante : `n` valeurs, dont la dernière est `x`.
fn moyenne(avant: Option<u8>, n: usize, x: u8) -> u8 {
    match avant {
        None => x,
        Some(m) => ((f32::from(m) * (n - 1) as f32 + f32::from(x)) / n as f32).round() as u8,
    }
}

/// Santé des personnes choisies (A-17, A-18) : jauges moyennes, en %, arrondies à 5 % (le
/// panneau ne se refait qu'à un vrai changement), et le nombre de chacun des états.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResumeSante {
    /// (nom, pourcentage, une jauge haute est mauvaise) : moral, fatigue, faim, soif, usure, expérience.
    pub jauges: Vec<(&'static str, u8, bool)>,
    /// États : (libellé, nombre), ceux qui en ont seulement.
    pub etats: Vec<(&'static str, usize)>,
}

/// Résumé de santé des personnes choisies ; `None` sans personne (véhicules, aéronefs seuls).
pub fn sante(sel: &Selection, unites: &[UniteVue]) -> Option<ResumeSante> {
    let v: Vec<_> = unites.iter().filter(|u| sel.0.contains(&u.numero)).filter_map(|u| u.sante).collect();
    if v.is_empty() {
        return None;
    }
    let n = v.len() as f32;
    let moy = |f: fn(&beta1_common::protocol::SanteVue) -> u8| {
        let m = v.iter().map(|s| f32::from(f(s))).sum::<f32>() / n / 255.0 * 100.0;
        ((m / 5.0).round() * 5.0).clamp(0.0, 100.0) as u8
    };
    let jauges = vec![
        ("Moral", moy(|s| s.moral), false),
        ("Fatigue", moy(|s| s.fatigue), true),
        ("Faim", moy(|s| s.faim), true),
        ("Soif", moy(|s| s.soif), true),
        ("Usure", moy(|s| s.usure), true),
        ("Expérience", moy(|s| s.experience), false),
    ];
    let etats = ETATS_SANTE
        .into_iter()
        .map(|(bit, nom)| (nom, v.iter().filter(|s| s.etat & bit != 0).count()))
        .filter(|(_, k)| *k > 0)
        .collect();
    Some(ResumeSante { jauges, etats })
}

/// États de santé `S_*`, en clair.
pub const ETATS_SANTE: [(u8, &str); 8] = {
    use beta1_common::protocol::{
        S_BLESSE, S_BLESSE_GUERRE, S_DEBANDADE, S_GRAVE, S_INAPTE, S_MALADE, S_OPERE, S_PSYCHIQUE,
    };
    [
        (S_BLESSE, "blessé léger"),
        (S_GRAVE, "blessé grave"),
        (S_OPERE, "opéré"),
        (S_PSYCHIQUE, "blessé psychique"),
        (S_MALADE, "malade"),
        (S_DEBANDADE, "en débandade"),
        (S_BLESSE_GUERRE, "blessé de guerre"),
        (S_INAPTE, "inapte"),
    ]
};

/// États de santé `S_*` en clair (« blessé grave, malade ») ; vide s'il va bien.
pub fn etat_sante(etat: u8) -> String {
    ETATS_SANTE.iter().filter(|(bit, _)| etat & bit != 0).map(|(_, nom)| *nom).collect::<Vec<_>>().join(", ")
}

/// Contenant dont la fiche est ouverte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contenant {
    /// Un bâtiment (B-02) : ses occupants en sortent.
    Batiment,
    /// Un véhicule ou un aéronef (son numéro) : ses passagers en débarquent.
    Vehicule(u32),
}

/// Un occupant, sur une ligne de la fiche.
#[derive(Debug, Clone, PartialEq)]
pub struct Occupant {
    /// Numéro (celui des ordres).
    pub numero: u32,
    /// Nom de son type.
    pub nom: String,
    /// États de santé en clair ; vide s'il va bien.
    pub etat: String,
}

/// Fiche d'un contenant : qui est dedans, et ce qu'on peut leur ordonner.
#[derive(Debug, Clone, PartialEq)]
pub struct Fiche {
    pub contenant: Contenant,
    /// Nom du contenant (« Bâtiment », le type du véhicule).
    pub nom: String,
    /// Occupants, par numéro.
    pub occupants: Vec<Occupant>,
    /// Combien à bord (la liste d'un véhicule arrive à part : elle peut manquer un instant).
    pub nombre: usize,
    /// Zombies entrés (bâtiment).
    pub zombies: u32,
    /// Pourquoi personne ne peut descendre seul maintenant (aéronef en vol, sur un pont).
    pub bloque: Option<&'static str>,
    /// Tous peuvent descendre ensemble (sur un pont, ils passent à bord du navire).
    pub tous: bool,
    /// Le véhicule roule : ceux qu'on fait descendre attendront l'arrêt.
    pub en_marche: bool,
}

/// Fiche du bâtiment `batiment` (sa tile, son identifiant) : vide s'il n'est pas dans la liste
/// des bâtiments occupés (ses occupants sont à sa porte, dans la liste des unités).
pub fn fiche_batiment(
    batiment: (beta1_common::geo::TileId, u64),
    batiments: &[beta1_common::protocol::BatimentVue],
    unites: &[UniteVue],
    c: Option<&Catalogue>,
    textes: &Textes,
) -> Fiche {
    let b = batiments.iter().find(|b| (b.tile, b.batiment) == batiment);
    let occupants: Vec<Occupant> = b
        .into_iter()
        .flat_map(|b| &b.occupants)
        .filter_map(|n| unites.iter().find(|u| u.numero == *n))
        .map(|u| Occupant {
            numero: u.numero,
            nom: c.map_or_else(|| "Unité".to_owned(), |c| textes.nom_unite(c, u.genre)),
            etat: u.sante.map(|s| etat_sante(s.etat)).unwrap_or_default(),
        })
        .collect();
    Fiche {
        contenant: Contenant::Batiment,
        nom: "Bâtiment".to_owned(),
        nombre: b.map_or(0, |b| b.occupants.len()),
        occupants,
        zombies: b.map_or(0, |b| b.zombies),
        bloque: None,
        tous: true,
        en_marche: false,
    }
}

/// Fiche du véhicule ou de l'aéronef choisi, s'il n'y en a qu'un dans la sélection : ses
/// passagers, d'après la dernière liste reçue (`passagers`) s'il en compte.
pub fn fiche_vehicule(
    sel: &Selection,
    unites: &[UniteVue],
    aeronefs: &[AeronefVue],
    passagers: &BTreeMap<u32, Vec<beta1_common::protocol::PassagerVue>>,
    c: Option<&Catalogue>,
    textes: &Textes,
) -> Option<Fiche> {
    let vehicules = unites.iter().filter(|u| sel.0.contains(&u.numero) && crate::selection::a_des_places(c, u));
    let vehicules = vehicules.map(|u| {
        let nombre = u.vehicule.map_or(0, |e| usize::from(e.passagers));
        let nom = c.map_or_else(|| "Véhicule".to_owned(), |c| textes.nom_unite(c, u.genre));
        (u.numero, nom, nombre, (), u.drapeaux & U_EN_MARCHE != 0)
    });
    let appareils = aeronefs.iter().filter(|a| sel.0.contains(&a.numero) && a.passagers > 0).map(|a| {
        let (bloque, tous) = match (a.phase, a.pont) {
            (PhaseVol::Pose, None) => (None, true),
            (PhaseVol::Pose, Some(_)) => (Some("Sur un pont d'envol : tous passent à bord du navire"), true),
            _ => (Some("En vol : ils descendront une fois posé"), false),
        };
        let nom = c.map_or_else(|| "Aéronef".to_owned(), |c| textes.nom_aeronef(c, a.genre));
        (a.numero, nom, usize::from(a.passagers), (bloque, tous), false)
    });
    let mut contenants = vehicules.map(|(n, nom, k, _, m)| (n, nom, k, (None, true), m)).chain(appareils);
    let (numero, nom, nombre, (bloque, tous), en_marche) = contenants.next()?;
    if contenants.next().is_some() {
        return None;
    }
    let liste = passagers.get(&numero).filter(|_| nombre > 0).map(Vec::as_slice).unwrap_or_default();
    let occupants = liste
        .iter()
        .map(|p| Occupant {
            numero: p.numero,
            nom: c.map_or_else(|| "Unité".to_owned(), |c| textes.nom_unite(c, p.genre)),
            etat: etat_sante(p.etat),
        })
        .collect();
    Some(Fiche { contenant: Contenant::Vehicule(numero), nom, occupants, nombre, zombies: 0, bloque, tous, en_marche })
}

/// Ordre en cours de la sélection.
#[derive(Debug, Clone, PartialEq)]
pub enum OrdreEnCours {
    /// Aucune unité n'a de but : elles tiennent.
    Tenir,
    /// Toutes vont au même but, à `distance` m, en ≈ `secondes` : par l'itinéraire réel de
    /// la plus longue à arriver s'il est connu (`route`), sinon à vol d'oiseau du centre de
    /// la sélection, à la vitesse de marche du plus lent.
    Rejoindre { but: Pos, distance: f32, secondes: Option<f32>, route: Route },
    /// Des buts différents.
    Divers,
    /// Tous les choisis sont des aéronefs en patrouille sur des circuits de même forme.
    Patrouiller { forme: Forme, rayon: u16 },
    /// Des aéronefs au même travail : son nom, ce qu'ils en font.
    Appareils(&'static str, &'static str),
}

/// Le travail d'un aéronef qui n'est ni un but ni un circuit : fret, navette, appontage.
fn travail(a: &AeronefVue) -> Option<(&'static str, &'static str)> {
    use beta1_common::protocol::EtapeFret;
    let au_sol = a.phase == PhaseVol::Pose;
    if a.pont.is_some() && !au_sol {
        return Some(("Embarquer", "va se poser sur le pont du navire"));
    }
    let f = a.fret?;
    let nom = if f.navette { "Navette de largage" } else { "Charger" };
    let quoi = match (f.etape, f.navette) {
        (EtapeFret::VersDepot, _) => "va au dépôt",
        (EtapeFret::Chargement, _) => "charge au dépôt",
        (EtapeFret::VersDestination, true) if au_sol => "chargé, va décoller",
        (EtapeFret::VersDestination, true) => "largue sur l'axe, puis rentre",
        (EtapeFret::VersDestination, false) => "livre",
        (EtapeFret::Dechargement, _) => "décharge",
    };
    Some((nom, quoi))
}

/// Milieu de plusieurs positions.
pub fn milieu(pos: &[Pos]) -> Option<Pos> {
    let p0 = *pos.first()?;
    let n = pos.len() as f32;
    let (sx, sy) = pos.iter().fold((0.0, 0.0), |(x, y), p| {
        let v = p0.vector_to(*p);
        (x + v[0], y + v[1])
    });
    Some(p0.offset([sx / n, sy / n]))
}

/// Centre de la sélection (unités et aéronefs vus), s'il y en a.
pub fn centre(sel: &Selection, unites: &[UniteVue], aeronefs: &[AeronefVue]) -> Option<Pos> {
    let pos: Vec<Pos> = unites
        .iter()
        .filter(|u| sel.0.contains(&u.numero))
        .map(|u| u.pos)
        .chain(aeronefs.iter().filter(|a| sel.0.contains(&a.numero)).map(|a| a.pos))
        .collect();
    milieu(&pos)
}

/// Ordre en cours : but commun, distance et durée par l'itinéraire réel s'il est connu
/// (`itineraires`), sinon estimée à vol d'oiseau à la vitesse de marche du plus lent.
pub fn ordre_en_cours(
    sel: &Selection,
    unites: &[UniteVue],
    aeronefs: &[AeronefVue],
    c: Option<&Catalogue>,
    itineraires: &BTreeMap<u32, ItineraireRecu>,
) -> Option<OrdreEnCours> {
    let choisies: Vec<&UniteVue> = unites.iter().filter(|u| sel.0.contains(&u.numero)).collect();
    let appareils: Vec<&AeronefVue> = aeronefs.iter().filter(|a| sel.0.contains(&a.numero)).collect();
    if choisies.is_empty() && appareils.is_empty() {
        return None;
    }
    if choisies.is_empty()
        && let Some(p) = appareils.first().and_then(|a| a.patrouille)
        && appareils.iter().all(|a| a.patrouille.is_some_and(|q| q.forme == p.forme))
    {
        return Some(OrdreEnCours::Patrouiller { forme: p.forme, rayon: p.rayon });
    }
    if choisies.is_empty()
        && let Some(t) = appareils.first().and_then(|a| travail(a))
        && appareils.iter().all(|a| travail(a).is_some_and(|x| x.0 == t.0))
    {
        let pareils = appareils.iter().all(|a| travail(a) == Some(t));
        return Some(OrdreEnCours::Appareils(t.0, if pareils { t.1 } else { "chacun son étape" }));
    }
    let buts: Vec<Option<Pos>> = choisies.iter().map(|u| u.but).chain(appareils.iter().map(|a| a.but)).collect();
    if buts.iter().all(Option::is_none) {
        return Some(OrdreEnCours::Tenir);
    }
    let premier = buts.iter().flatten().next().copied()?;
    // Une formation : les buts d'un même ordre sont à quelques mètres les uns des autres.
    let communs = buts.iter().all(|b| b.is_some_and(|b| b.distance(premier) < 30.0));
    if !communs {
        return Some(OrdreEnCours::Divers);
    }
    let depart = centre(sel, unites, aeronefs)?;
    let distance = depart.distance(premier);
    let vitesse = choisies
        .iter()
        .filter_map(|u| c.and_then(|c| c.unites().get(usize::from(u.genre))).map(|t| t.vitesse_marche))
        .chain(
            appareils.iter().filter_map(|a| c.and_then(|c| c.aeronefs().get(usize::from(a.genre))).map(|t| t.vitesse)),
        )
        .fold(f32::INFINITY, f32::min);
    let secondes = (vitesse.is_finite() && vitesse > 0.0).then(|| distance / vitesse);
    let au_sol: Vec<&UniteVue> = choisies.iter().copied().filter(|u| u.but.is_some()).collect();
    let route = crate::itineraires::route(&au_sol, !appareils.is_empty(), itineraires);
    if let Route::Reelle(r) = &route {
        return Some(OrdreEnCours::Rejoindre { but: premier, distance: r.distance, secondes: r.secondes, route });
    }
    Some(OrdreEnCours::Rejoindre { but: premier, distance, secondes, route })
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

/// « 412 m », « 1,2 km », « 38 km ».
pub fn distance(m: f32) -> String {
    if m < 1000.0 {
        format!("{} m", (m / 10.0).round() as u32 * 10)
    } else if m < 10_000.0 {
        format!("{} km", virgule(m / 1000.0))
    } else {
        format!("{} km", (m / 1000.0).round() as u32)
    }
}

/// « ≈ 5 min », « ≈ 1 h 20 ».
pub fn duree(s: f32) -> String {
    let mn = (s / 60.0).round().max(1.0) as u32;
    if mn < 60 { format!("≈ {mn} min") } else { format!("≈ {} h {:02}", mn / 60, mn % 60) }
}

/// Détail d'un trajet : « 1,2 km · ≈ 15 min » par la route réelle ; à vol d'oiseau
/// tant que l'itinéraire est en calcul ; « aucun chemin » s'il n'y en a pas.
pub fn trajet(d: f32, secondes: Option<f32>, route: &Route) -> String {
    match (route, secondes) {
        (Route::Aucune, _) => "aucun chemin vers ce but".to_owned(),
        (Route::Calcul, _) => format!("{} à vol d'oiseau · itinéraire en calcul", distance(d)),
        (_, Some(s)) => format!("{} · {}", distance(d), duree(s)),
        (_, None) => distance(d),
    }
}

fn virgule(x: f32) -> String {
    format!("{x:.1}").replace('.', ",")
}

/// Ordres de la barre, dans l'ordre d'affichage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ordre {
    Rejoindre,
    Tenir,
    Embarquer,
    Debarquer,
    Patrouiller,
    Frapper,
    MissionDeFeu,
    Larguer,
    Charger,
    Ravitailler,
    Approvisionner,
    Decontaminer,
    Transborder,
}

impl Ordre {
    pub const TOUS: [Ordre; 13] = [
        Ordre::Rejoindre,
        Ordre::Tenir,
        Ordre::Embarquer,
        Ordre::Debarquer,
        Ordre::Patrouiller,
        Ordre::Frapper,
        Ordre::MissionDeFeu,
        Ordre::Larguer,
        Ordre::Charger,
        Ordre::Ravitailler,
        Ordre::Approvisionner,
        Ordre::Decontaminer,
        Ordre::Transborder,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Ordre::Rejoindre => "Rejoindre",
            Ordre::Tenir => "Tenir",
            Ordre::Embarquer => "Embarquer",
            Ordre::Debarquer => "Débarquer",
            Ordre::Patrouiller => "Patrouiller",
            Ordre::Frapper => "Frapper",
            Ordre::MissionDeFeu => "Mission de feu",
            Ordre::Larguer => "Larguer",
            Ordre::Charger => "Charger",
            Ordre::Ravitailler => "Ravitailler",
            Ordre::Approvisionner => "Approvisionner",
            Ordre::Decontaminer => "Décontaminer",
            Ordre::Transborder => "Navette",
        }
    }

    /// Icône (`icones/ordres/<icone>.png` de la publication d'assets).
    pub fn icone(self) -> &'static str {
        match self {
            Ordre::Rejoindre => "deplacer",
            Ordre::Tenir => "tenir",
            Ordre::Embarquer => "embarquer",
            Ordre::Debarquer => "debarquer",
            Ordre::Patrouiller => "patrouille-cercle",
            Ordre::Frapper => "axe-de-frappe",
            Ordre::MissionDeFeu => "mission-de-feu",
            Ordre::Larguer => "axe-de-largage",
            Ordre::Charger => "charger",
            Ordre::Ravitailler => "ravitailler-groupe",
            Ordre::Approvisionner => "approvisionner-chantiers",
            Ordre::Decontaminer => "decontaminer",
            Ordre::Transborder => "navette",
        }
    }

    /// Touche ou geste.
    pub fn touche(self) -> &'static str {
        match self {
            Ordre::Rejoindre | Ordre::Embarquer | Ordre::Approvisionner | Ordre::Transborder => "clic dr.",
            Ordre::Tenir => "T",
            Ordre::Debarquer => "B",
            Ordre::Patrouiller => "P",
            Ordre::Frapper => "F",
            Ordre::MissionDeFeu => "G",
            Ordre::Larguer => "L",
            Ordre::Charger => "C",
            Ordre::Ravitailler => "V",
            Ordre::Decontaminer => "X",
        }
    }
}

/// Le type `genre` a-t-il du fret (véhicule logistique) ?
pub fn a_fret(c: Option<&Catalogue>, genre: u16) -> bool {
    c.and_then(|c| c.unites().get(usize::from(genre)))
        .is_some_and(|t| t.vehicule.as_ref().is_some_and(|v| v.fret.is_some()))
}

/// Véhicules à fret de la sélection : ceux qui exécutent `Ravitailler`.
pub fn vehicules_fret(sel: &Selection, unites: &[UniteVue], c: Option<&Catalogue>) -> Vec<u32> {
    unites.iter().filter(|u| sel.0.contains(&u.numero) && a_fret(c, u.genre)).map(|u| u.numero).collect()
}

/// Le type d'aéronef `genre` largue-t-il du fret en plateformes ?
pub fn largueur(c: Option<&Catalogue>, genre: u16) -> bool {
    c.and_then(|c| c.aeronefs().get(usize::from(genre))).is_some_and(|t| t.largage.is_some())
}

/// Un avion porte-t-il une arme nucléaire ? (Le panneau d'ordres refuse alors l'axe de frappe ;
/// celui de dissuasion propose la frappe, sur un vote.)
pub(crate) fn arme_nucleaire(c: Option<&Catalogue>, a: &AeronefVue) -> bool {
    c.is_some_and(|c| a.emport > 0 && chargement(c, a, a.chargement).is_some_and(|(b, _)| nucleaire(c, b)))
}

/// Un avion a-t-il de quoi traiter un axe : des bombes ou de l'eau à bord, ou de quoi écoper en vol
/// (A-06) ?
pub(crate) fn bombardier(c: Option<&Catalogue>, a: &AeronefVue) -> bool {
    let genre = c.and_then(|c| c.aeronefs().get(usize::from(a.genre)));
    a.emport > 0 || genre.is_some_and(|t| t.ecopage.is_some())
}

/// Bombe et nombre d'un chargement d'un avion.
fn chargement(c: &Catalogue, a: &AeronefVue, k: u8) -> Option<(beta1_common::catalogue::IdBombe, u16)> {
    c.aeronefs().get(usize::from(a.genre))?.emport(k)
}

/// La bombe est nucléaire.
fn nucleaire(c: &Catalogue, b: beta1_common::catalogue::IdBombe) -> bool {
    c.bombe(b).is_some_and(|t| t.nucleaire.is_some())
}

/// Le type d'aéronef `genre` a-t-il du fret (avion de transport) ?
pub fn aeronef_a_fret(c: Option<&Catalogue>, genre: u16) -> bool {
    c.and_then(|c| c.aeronefs().get(usize::from(genre))).is_some_and(|t| t.fret.is_some())
}

/// Porteurs de fret de la sélection, par numéro : véhicules à fret et avions de transport,
/// ceux qui exécutent `Charger`.
pub fn porteurs_fret(sel: &Selection, unites: &[UniteVue], aeronefs: &[AeronefVue], c: Option<&Catalogue>) -> Vec<u32> {
    let mut v = vehicules_fret(sel, unites, c);
    v.extend(aeronefs.iter().filter(|a| sel.0.contains(&a.numero) && aeronef_a_fret(c, a.genre)).map(|a| a.numero));
    v.sort_unstable();
    v
}

/// Où décharger, d'après le clic en `p` : sur une unité (à `rayon` m) auprès d'elle,
/// sinon près du centre d'un dépôt ouvert (à `rayon` m, 15 m au moins) dans ce dépôt, sinon
/// au sol en ce point. `unites` : (numéro, position) des unités qu'on peut ravitailler.
pub fn destination(p: Pos, depots: &[DepotVue], unites: &[(u32, Pos)], rayon: f32) -> Destination {
    let plus_proche = |l: &mut dyn Iterator<Item = (u32, Pos)>, r: f32| {
        l.map(|(n, q)| (q.distance(p), n)).filter(|(d, _)| *d <= r).min_by(|a, b| a.0.total_cmp(&b.0)).map(|x| x.1)
    };
    if let Some(n) = plus_proche(&mut unites.iter().copied(), rayon) {
        return Destination::Unite(n);
    }
    if let Some(n) = plus_proche(&mut depots.iter().filter(|d| !d.ferme).map(|d| (d.numero, d.pos)), rayon.max(15.0)) {
        return Destination::Depot(n);
    }
    Destination::Point(p)
}

/// Cargaison totale par ressource des véhicules `numeros` dont on a reçu la cargaison :
/// (nom et colis, quantité), dans l'ordre du catalogue, puis leurs conteneurs ; `None` si aucun
/// n'en a.
pub fn cargaison(
    numeros: &[u32],
    cargaisons: &BTreeMap<u32, CargaisonVue>,
    c: Option<&Catalogue>,
    textes: &Textes,
) -> Option<Vec<(String, String)>> {
    let mut total: BTreeMap<u16, f32> = BTreeMap::new();
    let mut emballes: Vec<EmballeVue> = Vec::new();
    let mut conteneurs = Vec::new();
    let mut vue = false;
    for x in numeros.iter().filter_map(|n| cargaisons.get(n)) {
        vue = true;
        for &(r, q) in &x.lots {
            *total.entry(r).or_default() += q;
        }
        conteneurs.extend_from_slice(&x.conteneurs);
        for e in &x.emballes {
            match emballes.iter_mut().find(|t| t.ressource == e.ressource) {
                Some(t) => (t.caisses, t.palettes) = (t.caisses + e.caisses, t.palettes + e.palettes),
                None => emballes.push(*e),
            }
        }
    }
    vue.then(|| {
        let lots = total.into_iter().filter(|(_, q)| *q > 0.0);
        let lots = lots.map(|l| crate::emballage::lot(c, textes, &emballes, l));
        lots.chain(crate::emballage::conteneurs(c, textes, &conteneurs)).collect()
    })
}

/// Un ordre est possible, ou pourquoi il ne l'est pas.
pub fn possible(
    o: Ordre,
    sel: &Selection,
    unites: &[UniteVue],
    aeronefs: &[AeronefVue],
    c: Option<&Catalogue>,
) -> Result<(), &'static str> {
    if sel.0.is_empty() {
        return Err("Aucune unité choisie.");
    }
    // Une munition en vol ne reçoit pas d'ordre : il faut au moins une unité ou un aéronef.
    if !unites.iter().any(|u| sel.0.contains(&u.numero)) && !aeronefs.iter().any(|a| sel.0.contains(&a.numero)) {
        return Err("Une munition en vol ne reçoit pas d'ordre.");
    }
    match o {
        Ordre::Rejoindre | Ordre::Tenir => Ok(()),
        Ordre::Embarquer => {
            let soldats = unites.iter().any(|u| sel.0.contains(&u.numero) && u.vehicule.is_none());
            if !soldats {
                return Err("Seuls des soldats embarquent.");
            }
            let Some(centre) = centre(sel, unites, aeronefs) else { return Err("Aucune unité choisie.") };
            let vehicule = unites.iter().any(|u| {
                u.vehicule.is_some()
                    && u.drapeaux & U_EN_MARCHE == 0
                    && crate::selection::a_des_places(c, u)
                    && u.pos.distance(centre) <= PORTEE_EMBARQUER
            });
            let aeronef =
                aeronefs.iter().any(|a| a.phase == PhaseVol::Pose && a.pos.distance(centre) <= PORTEE_EMBARQUER);
            if vehicule || aeronef {
                Ok(())
            } else {
                Err("Aucun véhicule ni aéronef ami à l'arrêt, avec des places, à portée de la sélection.")
            }
        }
        Ordre::Patrouiller => {
            if aeronefs.iter().any(|a| sel.0.contains(&a.numero)) {
                Ok(())
            } else {
                Err(
                    "Un circuit, pour les aéronefs. Au sol et en mer : Maj + clic droit à chaque point, puis sur le premier.",
                )
            }
        }
        Ordre::Charger => {
            if porteurs_fret(sel, unites, aeronefs, c).is_empty() {
                Err("Aucun véhicule logistique ni avion de transport choisi : seuls eux chargent du fret.")
            } else {
                Ok(())
            }
        }
        Ordre::Decontaminer => {
            if unites.iter().any(|u| sel.0.contains(&u.numero) && u.vehicule.is_none()) {
                Ok(())
            } else {
                Err("Seuls des fantassins décontaminent : ils ramassent les corps et les mettent en tas.")
            }
        }
        Ordre::Approvisionner => {
            if vehicules_fret(sel, unites, c).is_empty() {
                Err("Aucun véhicule logistique choisi : seul un véhicule à fret approvisionne des chantiers.")
            } else {
                Ok(())
            }
        }
        Ordre::Ravitailler => {
            if vehicules_fret(sel, unites, c).is_empty() {
                Err("Aucun véhicule logistique choisi : seul un véhicule à fret ravitaille un groupe.")
            } else {
                Ok(())
            }
        }
        Ordre::Frapper => {
            let choisis = || aeronefs.iter().filter(|a| sel.0.contains(&a.numero) && bombardier(c, a));
            if choisis().next().is_none() {
                Err("Aucun aéronef choisi n'a de bombes ni d'eau à bord.")
            } else if choisis().all(|a| arme_nucleaire(c, a)) {
                Err("Arme nucléaire : « Frappe nucléaire » dans son panneau d'armement (vote des joueurs).")
            } else {
                Ok(())
            }
        }
        Ordre::MissionDeFeu => {
            let indirecte = |u: &UniteVue| {
                c.and_then(|c| {
                    let t = c.unites().get(usize::from(u.genre))?;
                    Some(
                        t.armes
                            .iter()
                            .any(|d| c.armes().get(usize::from(d.arme.0)).is_some_and(|a| a.indirect.is_some())),
                    )
                })
                .unwrap_or(false)
            };
            if unites.iter().any(|u| sel.0.contains(&u.numero) && indirecte(u)) {
                Ok(())
            } else {
                Err("Aucune pièce d'artillerie choisie : seules elles tirent une mission de feu.")
            }
        }
        Ordre::Larguer => {
            if aeronefs.iter().any(|a| sel.0.contains(&a.numero) && largueur(c, a.genre)) {
                Ok(())
            } else {
                Err("Aucun avion choisi ne largue de fret.")
            }
        }
        Ordre::Debarquer => {
            let v = unites.iter().any(|u| sel.0.contains(&u.numero) && u.vehicule.is_some_and(|e| e.passagers > 0));
            let a = aeronefs.iter().any(|a| sel.0.contains(&a.numero) && a.passagers > 0);
            if v || a { Ok(()) } else { Err("Aucun véhicule ni aéronef choisi n'a de passagers.") }
        }
        // Les navires ne sont pas dans ces listes : l'interface l'accorde aux engins ([`engins`]).
        // Un avion qui largue du fret, lui, en fait une navette de largage.
        Ordre::Transborder => {
            if aeronefs.iter().any(|a| sel.0.contains(&a.numero) && largueur(c, a.genre)) {
                Ok(())
            } else {
                Err("Ni engin de débarquement ni avion de transport choisi : seuls eux font la navette.")
            }
        }
    }
}

/// Couleurs du symbole : fond (ami), trait (papier).
pub const FOND_AMI: [u8; 4] = [0x6f, 0x8d, 0xb5, 0xff];
pub const TRAIT: [u8; 4] = [0xec, 0xe4, 0xd0, 0xff];

/// Symbole en pixels RGBA (`l` × `h`), fond transparent autour du cadre.
pub fn pixels(s: Symbole, l: u32, h: u32) -> Vec<u8> {
    let mut px = vec![0u8; (l * h * 4) as usize];
    let mut poser = |x: i32, y: i32, c: [u8; 4]| {
        if (0..l as i32).contains(&x) && (0..h as i32).contains(&y) {
            let i = ((y as u32 * l + x as u32) * 4) as usize;
            px[i..i + 4].copy_from_slice(&c);
        }
    };
    let (x1, y1) = (l as i32 - 1, h as i32 - 1);
    // Fond, puis cadre de 2 px.
    for y in 0..=y1 {
        for x in 0..=x1 {
            let bord = x < 2 || y < 2 || x > x1 - 2 || y > y1 - 2;
            poser(x, y, if bord { TRAIT } else { FOND_AMI });
        }
    }
    let mut ligne = |a: (i32, i32), b: (i32, i32)| {
        // Bresenham, 2 px d'épaisseur.
        let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
        let (sx, sy) = (if a.0 < b.0 { 1 } else { -1 }, if a.1 < b.1 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (a.0, a.1, dx + dy);
        loop {
            poser(x, y, TRAIT);
            poser(x + 1, y, TRAIT);
            if x == b.0 && y == b.1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    };
    let (cx, cy) = (x1 / 2, y1 / 2);
    match s {
        Symbole::Infanterie | Symbole::Chef | Symbole::Mitrailleur => {
            ligne((2, 2), (x1 - 3, y1 - 2));
            ligne((x1 - 3, 2), (2, y1 - 2));
            if s == Symbole::Chef {
                ligne((cx - l as i32 / 5, y1 - 5), (cx + l as i32 / 5, y1 - 5));
            }
            if s == Symbole::Mitrailleur {
                ligne((cx, 4), (cx, y1 - 4));
                ligne((cx - 4, 8), (cx, 4));
                ligne((cx + 4, 8), (cx, 4));
            }
        }
        Symbole::Chenilles => {
            let (g, d, b) = (l as i32 / 5, x1 - l as i32 / 5, y1 - h as i32 / 4);
            ligne((g + 3, cy), (d - 3, cy));
            ligne((g + 3, b), (d - 3, b));
            ligne((g, cy + 3), (g, b - 3));
            ligne((d - 1, cy + 3), (d - 1, b - 3));
            ligne((g, cy + 3), (g + 3, cy));
            ligne((g, b - 3), (g + 3, b));
            ligne((d - 1, cy + 3), (d - 4, cy));
            ligne((d - 1, b - 3), (d - 4, b));
        }
        Symbole::Roues => {
            let b = y1 - h as i32 / 4;
            for x in [l as i32 / 3, x1 - l as i32 / 3] {
                ligne((x - 2, b - 2), (x + 2, b - 2));
                ligne((x - 2, b + 2), (x + 2, b + 2));
                ligne((x - 2, b - 2), (x - 2, b + 2));
                ligne((x + 2, b - 2), (x + 2, b + 2));
            }
            ligne((l as i32 / 5, cy), (x1 - l as i32 / 5, cy));
        }
        Symbole::Helicoptere => {
            let (g, d) = (l as i32 / 5, x1 - l as i32 / 5);
            ligne((g, 5), (cx, cy));
            ligne((g, y1 - 5), (cx, cy));
            ligne((d, 5), (cx, cy));
            ligne((d, y1 - 5), (cx, cy));
            ligne((g, 5), (g, y1 - 5));
            ligne((d, 5), (d, y1 - 5));
        }
        Symbole::Drone => {
            ligne((l as i32 / 5, 6), (cx, y1 - 6));
            ligne((cx, y1 - 6), (x1 - l as i32 / 5, 6));
        }
        Symbole::Avion => {
            // Aile delta, plans canard et fuselage.
            let (nez, fuite, queue) = (4, y1 - 8, y1 - 4);
            let envergure = l as i32 / 4;
            ligne((cx, nez), (cx, queue));
            for s in [-1, 1] {
                ligne((cx, nez + 4), (cx + s * envergure, fuite));
                ligne((cx + s * envergure, fuite), (cx, fuite));
                ligne((cx, nez + 5), (cx + s * 5, nez + 7));
            }
        }
        Symbole::Munition => {
            // Corps fuselé couché, nez pointu à droite, ailettes à gauche.
            let (g, d) = (l as i32 / 4, x1 - l as i32 / 5);
            ligne((g, cy - 3), (d - 5, cy - 3));
            ligne((g, cy + 3), (d - 5, cy + 3));
            ligne((d - 5, cy - 3), (d, cy));
            ligne((d - 5, cy + 3), (d, cy));
            ligne((g, cy - 3), (g - 4, cy - 7));
            ligne((g, cy + 3), (g - 4, cy + 7));
        }
        Symbole::Navire => {
            // Coque de profil, pont, superstructure au milieu.
            let (g, d) = (l as i32 / 5, x1 - l as i32 / 5);
            ligne((g, cy + 4), (d, cy + 4));
            ligne((g - 3, cy), (g, cy + 4));
            ligne((d + 3, cy), (d, cy + 4));
            ligne((g - 3, cy), (d + 3, cy));
            ligne((cx - 3, cy), (cx - 3, cy - 5));
            ligne((cx - 3, cy - 5), (cx + 3, cy - 5));
            ligne((cx + 3, cy - 5), (cx + 3, cy));
        }
    }
    px
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::catalogue::{
        ClasseItineraire, Contenu, IdItineraire, Motorisation, Textes as Source, TypeAeronef, TypeUnite,
    };
    use beta1_common::geo::TileId;
    use beta1_common::protocol::{Attelage, EtatItineraire, EtatVehicule, PointItineraire};

    pub(crate) const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };

    pub(crate) fn u(numero: u32, genre: u16, d: [f32; 2]) -> UniteVue {
        UniteVue {
            numero,
            genre,
            pos: BREST.offset(d),
            cap: 0,
            drapeaux: 0,
            but: None,
            vehicule: None,
            munitions: [None; 4],
            tourelle: None,
            sante: None,
            tache: Default::default(),
        }
    }

    pub(crate) fn contenu() -> Contenu {
        let unite = |id: &str, iti: u8| TypeUnite {
            id: id.into(),
            itineraire: IdItineraire(iti),
            vitesse_marche: 1.4,
            vitesse_course: 3.5,
            armes: vec![],
            vehicule: None,
            seuil_alerte: 0.25,
            sanitaire: false,
            reaffectation: None,
            infirmier: false,
            civil: false,
            guidage: 0.0,
            reconnaissance: 0.0,
            experience: 0.0,
            inventaire: None,
            vue_de_nuit: None,
            abri: beta1_common::catalogue::Abri { menace: 1.0, rayon_menace: 60.0, pertes: 0.5, portee: 150.0 },
        };
        let vehicule = |id: &str, places, iti| TypeUnite {
            vitesse_marche: 10.0,
            vitesse_course: 15.0,
            vehicule: Some(Motorisation {
                places,
                carburant: beta1_common::catalogue::IdRessource(0),
                reservoir: 500.0,
                consommation: 0.0007,
                debit_plein: 1.7,
                portee_bruit: 1000.0,
                ecart: 12.0,
                longueur: 7.6,
                largeur: 3.0,
                vitesse_tourelle: 0.0,
                seuil_alerte: 0.2,
                souffle: [15.0, 40.0],
                gue: 1.0,
                fret: None,
                depannage: None,
                reparation: beta1_common::catalogue::Reparation { cout: vec![], duree: 4800.0 },
            }),
            ..unite(id, iti)
        };
        let classe = |id: &str, chenille| ClasseItineraire {
            id: id.into(),
            masse_t: 0,
            largeur_dm: 0,
            hauteur_dm: 0,
            chenille,
            vmax: [8; 7],
            pluie: 1.0,
            neige: 1.0,
        };
        Contenu {
            ressources: vec![beta1_common::catalogue::TypeRessource {
                id: "f-34".into(),
                unite: beta1_common::catalogue::UniteCompte::Litre,
                masse: 0.8,
                volume: 1.0,
            }],
            mods: vec![("base".into(), "0.1.0".into())],
            // Triés par identifiant, comme le catalogue les range.
            itineraires: vec![classe("chenille", true), classe("pieton", false)],
            unites: vec![
                unite("chef-de-groupe", 1),
                unite("fusilier", 1),
                vehicule("leclerc", 0, 0),
                unite("mitrailleur", 1),
                vehicule("vbci", 9, 1),
                // Véhicule logistique : du fret.
                {
                    let mut v = vehicule("vtl", 0, 0);
                    if let Some(m) = v.vehicule.as_mut() {
                        m.fret = Some(beta1_common::catalogue::Fret {
                            masse: 10_000.0,
                            volume: 20_000.0,
                            citerne: 0.0,
                            debit: 20.0,
                            levage: 0.0,
                        });
                    }
                    v
                },
            ],
            aeronefs: vec![TypeAeronef {
                id: "nh90-caiman-tth".into(),
                vitesse: 72.0,
                vitesse_verticale: 6.0,
                hauteur_croisiere: 150.0,
                longueur: 16.1,
                envergure: 16.3,
                places: 20,
                carburant: beta1_common::catalogue::IdRessource(0),
                reservoir: 2500.0,
                consommation: 0.18,
                debit_plein: 6.7,
                portee_bruit: 2000.0,
                voilure_fixe: None,
                chargements: Vec::new(),
                fret: None,
                largage: None,
                ecopage: None,
                reconnaissance: 0.0,
                armes: vec![],
                vue_de_nuit: None,
            }],
            textes: vec![Source {
                module: "base".into(),
                chemin: "locales/fr/base.ftl".into(),
                source: "unite-chef-de-groupe = Chef de groupe\nunite-fusilier = Fusilier\nunite-mitrailleur = Mitrailleur\nunite-vbci = VBCI\nunite-leclerc = Leclerc\naeronef-nh90-caiman-tth = NH90 Caïman\n".into(),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn cartes_des_navires() {
        use beta1_common::protocol::{EtapeNavette, NavetteVue, NavireVue};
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
        };
        let t = Textes::default();
        let noms = |rang: u16| Some(if rang == 0 { "Tonnerre" } else { "" }.to_owned());
        let mut navires = [n(1, 0, false, 0, 2), n(2, 1, false, 11, 0), n(3, 1, true, 2, 0), n(4, 1, false, 0, 0)];
        navires[0].tonnes = 1254;
        let k = cartes_navires(&sel(&[1, 2, 3]), &navires, None, &t, noms);
        assert_eq!(k.len(), 2);
        assert_eq!((k[0].nombre, k[0].etat.clone(), k[0].symbole), (1, Etat::Vol("à flot"), Symbole::Navire));
        assert_eq!(k[0].nom, "Tonnerre (navire 0)");
        let cargaison =
            vec![("Embarcations".to_owned(), "2".to_owned()), ("Stocks".to_owned(), "1\u{202f}254 t".to_owned())];
        assert_eq!(k[0].cargaison, Some(cargaison));
        // Deux EDA-R choisies (la quatrième ne l'est pas) : l'échouée l'emporte, leurs unités s'ajoutent.
        assert_eq!((k[1].nombre, k[1].etat.clone(), k[1].passagers), (2, Etat::Vol("échoué"), Some(13)));
        assert_eq!((k[1].numeros.clone(), k[1].nom.as_str(), &k[1].cargaison), (vec![2, 3], "navire 1", &None));
        // Une navette l'emporte sur l'échouage.
        navires[1].navette = Some(NavetteVue { navire: 1, etape: EtapeNavette::Chargement });
        let k = cartes_navires(&sel(&[2, 3]), &navires, None, &t, noms);
        assert_eq!(k[0].etat, Etat::Vol("navette : charge"));
    }

    /// Catalogue d'essai avec un engin de débarquement (0) et un ferry (1).
    pub(crate) fn avec_navires() -> Catalogue {
        let mut c = contenu();
        let navire = |id: &str, embarcation, longueur| beta1_common::catalogue::TypeNavire {
            id: id.into(),
            vitesse: 9.0,
            virage: 0.1,
            tirant_eau: 1.3,
            longueur,
            largeur: 12.0,
            passagers: 100,
            vehicules: 2,
            embarcations: 0,
            embarcation,
            portee_bruit: 0.0,
            chargement: 0.0,
            charge: 0.0,
            pont: None,
        };
        c.navires = vec![navire("eda-r", true, 30.0), navire("ferry", false, 185.0)];
        Catalogue::new(c).unwrap()
    }

    /// Navire à `x` m à l'est de Brest, à flot et vide.
    pub(crate) fn n(numero: u32, genre: u16, x: f32) -> NavireVue {
        NavireVue {
            numero,
            genre,
            pos: BREST.offset([x, 0.0]),
            cap: 0,
            echoue: false,
            but: None,
            patrouille: None,
            unites: 0,
            embarcations: 0,
            tonnes: 0,
            rang: 0,
            navette: None,
            colons: 0,
        }
    }

    #[test]
    fn qui_vide_un_navire() {
        use beta1_common::protocol::{EtapeNavette, NavetteVue};
        let c = avec_navires();
        let c = Some(&c);
        let plein = |n: NavireVue| NavireVue { unites: 87, ..n };
        // Deux PHA à un kilomètre l'un de l'autre, leurs engins à l'eau près d'eux.
        let mut navires =
            vec![plein(n(1, 1, 0.0)), plein(n(2, 1, 1000.0)), n(3, 0, 150.0), n(4, 0, 900.0), n(5, 0, -300.0)];
        assert_eq!(engins_de(1, &navires, c), vec![3, 5], "chacun les siens");
        assert_eq!(engins_de(2, &navires, c), vec![4]);
        // Un engin qui vide déjà l'autre, ou qu'on a envoyé ailleurs, n'est pas pris.
        navires[2].navette = Some(NavetteVue { navire: 2, etape: EtapeNavette::VersPlage });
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
    fn route_d_un_navire() {
        use beta1_common::protocol::{EtapeNavette, NavetteVue, NavireVue};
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
        navires[2].navette = Some(NavetteVue { navire: 1, etape: EtapeNavette::Chargement });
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

    fn catalogue() -> Catalogue {
        Catalogue::new(contenu()).unwrap()
    }

    fn sel(n: &[u32]) -> Selection {
        Selection(n.iter().copied().collect())
    }

    #[test]
    fn munitions_en_vol() {
        let t = Textes::default();
        let m = |numero, reste| MunitionVue {
            numero,
            bombe: 0,
            pos: BREST,
            hauteur: 20_000,
            cap: 0,
            tireur: 7,
            but: BREST.offset([2000.0, 0.0]),
            reste,
        };
        let en_vol = [m(30, 400), m(31, 230), MunitionVue { tireur: 8, ..m(32, 100) }];
        // Avion choisi : ses bombes en vol ont leur carte, la plus proche de l'impact donne l'état.
        let k = cartes_munitions(&sel(&[7]), &en_vol, None, &t);
        assert_eq!(k.len(), 1);
        assert_eq!((k[0].nombre, k[0].numeros.clone(), k[0].symbole), (2, vec![30, 31], Symbole::Munition));
        assert_eq!(k[0].etat, Etat::Impact(12));
        // Bombe choisie seule : sa carte ; aucun ordre possible.
        let k = cartes_munitions(&sel(&[32]), &en_vol, None, &t);
        assert_eq!(k[0].numeros, [32]);
        assert!(cartes_munitions(&sel(&[1]), &en_vol, None, &t).is_empty());
        for o in [Ordre::Tenir, Ordre::Rejoindre, Ordre::Frapper] {
            assert_eq!(possible(o, &sel(&[32]), &[], &[], None), Err("Une munition en vol ne reçoit pas d'ordre."));
        }
        assert_eq!(possible(Ordre::Tenir, &sel(&[0, 32]), &[u(0, 1, [0.0, 0.0])], &[], None), Ok(()));
    }

    #[test]
    fn fiches_d_un_batiment_d_un_vehicule_et_d_un_aeronef() {
        use beta1_common::protocol::{BatimentVue, PassagerVue, S_GRAVE, S_MALADE, SanteVue};
        let c = catalogue();
        let t = Textes::new(&c);
        let b = (BREST.tile, 42u64);
        // Un bâtiment hors de la liste des bâtiments occupés : vide.
        let f = fiche_batiment(b, &[], &[], Some(&c), &t);
        assert_eq!((f.nombre, f.occupants.len(), f.zombies), (0, 0, 0));
        let sante = SanteVue { etat: S_GRAVE | S_MALADE, ..SanteVue::default() };
        let unites = vec![u(0, 0, [0.0, 0.0]), UniteVue { sante: Some(sante), ..u(1, 1, [0.0, 0.0]) }];
        let occupe = [BatimentVue { tile: b.0, batiment: b.1, occupants: vec![0, 1], zombies: 2 }];
        let f = fiche_batiment(b, &occupe, &unites, Some(&c), &t);
        assert_eq!((f.nombre, f.zombies, f.contenant, f.tous), (2, 2, Contenant::Batiment, true));
        let lignes: Vec<(&str, &str)> = f.occupants.iter().map(|o| (o.nom.as_str(), o.etat.as_str())).collect();
        assert_eq!(lignes, [("Chef de groupe", ""), ("Fusilier", "blessé grave, malade")]);

        // Un VBCI choisi : ses passagers, d'après la liste reçue.
        let vbci = UniteVue {
            vehicule: Some(EtatVehicule { carburant: 255, passagers: 2, perte: 0, attelage: Attelage::Libre }),
            ..u(9, 4, [20.0, 0.0])
        };
        let mut passagers = BTreeMap::new();
        let p = |numero, genre, etat| PassagerVue { numero, genre, etat };
        passagers.insert(9, vec![p(3, 3, 0), p(5, 1, S_GRAVE)]);
        let unites = vec![u(0, 0, [0.0, 0.0]), vbci];
        let f = fiche_vehicule(&sel(&[9]), &unites, &[], &passagers, Some(&c), &t).unwrap();
        assert_eq!(
            (f.contenant, f.nom.as_str(), f.nombre, f.bloque, f.tous),
            (Contenant::Vehicule(9), "VBCI", 2, None, true)
        );
        let lignes: Vec<(u32, &str)> = f.occupants.iter().map(|o| (o.numero, o.etat.as_str())).collect();
        assert_eq!(lignes, [(3, ""), (5, "blessé grave")]);
        // Avec d'autres unités choisies, la fiche du seul véhicule ; en marche, ils attendront l'arrêt.
        let roule = vec![u(0, 0, [0.0, 0.0]), UniteVue { drapeaux: U_EN_MARCHE, ..vbci }];
        assert!(fiche_vehicule(&sel(&[0, 9]), &roule, &[], &passagers, Some(&c), &t).unwrap().en_marche);
        // Vidé : la dernière liste reçue ne compte plus.
        let vide = [UniteVue {
            vehicule: Some(EtatVehicule { carburant: 255, passagers: 0, perte: 0, attelage: Attelage::Libre }),
            ..vbci
        }];
        assert!(fiche_vehicule(&sel(&[9]), &vide, &[], &passagers, Some(&c), &t).unwrap().occupants.is_empty());
        // Un fantassin n'a pas de fiche ; deux véhicules non plus.
        assert!(fiche_vehicule(&sel(&[0]), &unites, &[], &passagers, Some(&c), &t).is_none());
        let deux = [vbci, UniteVue { numero: 10, ..vbci }];
        assert!(fiche_vehicule(&sel(&[9, 10]), &deux, &[], &passagers, Some(&c), &t).is_none());

        // Un NH90 : posé, chacun peut descendre ; sur un pont, tous ensemble ; en vol, personne.
        let nh90 = AeronefVue {
            numero: 20,
            genre: 0,
            pos: BREST,
            hauteur: 0,
            cap: 0,
            phase: PhaseVol::Pose,
            carburant: 255,
            passagers: 1,
            but: None,
            patrouille: None,
            emport: 0,
            chargement: 0,
            frappe: None,
            emplacement: None,
            pont: None,
            munitions: 0,
            fret: None,
        };
        passagers.insert(20, vec![p(6, 1, 0)]);
        let fiche = |a: AeronefVue| fiche_vehicule(&sel(&[20]), &[], &[a], &passagers, Some(&c), &t).unwrap();
        let f = fiche(nh90);
        assert_eq!((f.occupants.len(), f.bloque, f.tous), (1, None, true));
        let f = fiche(AeronefVue { pont: Some(3), ..nh90 });
        assert!(f.bloque.is_some() && f.tous);
        let f = fiche(AeronefVue { phase: PhaseVol::Croisiere, ..nh90 });
        assert!(f.bloque.is_some() && !f.tous);
        // Sans passager, un aéronef n'a pas de fiche.
        assert!(
            fiche_vehicule(&sel(&[20]), &[], &[AeronefVue { passagers: 0, ..nh90 }], &passagers, Some(&c), &t)
                .is_none()
        );
    }

    #[test]
    fn cartes_par_type() {
        let c = catalogue();
        let t = Textes::new(&c);
        let mut unites = vec![u(0, 0, [0.0, 0.0]), u(1, 1, [1.0, 0.0]), u(2, 1, [2.0, 0.0]), u(3, 3, [3.0, 0.0])];
        unites[2].drapeaux = U_MORDUE | U_EN_MARCHE;
        unites.push(UniteVue {
            vehicule: Some(EtatVehicule { carburant: 255, passagers: 3, perte: 0, attelage: Attelage::Libre }),
            ..u(9, 4, [20.0, 0.0])
        });
        let k = cartes(&sel(&[0, 1, 2, 3, 9]), &unites, &[], Some(&c), &t);
        let noms: Vec<(&str, usize)> = k.iter().map(|k| (k.nom.as_str(), k.nombre)).collect();
        assert_eq!(noms, [("Chef de groupe", 1), ("Fusilier", 2), ("Mitrailleur", 1), ("VBCI", 1)]);
        assert_eq!(k[1].mordues, 1);
        assert_eq!(k[1].membres, [false, true]);
        assert_eq!(k[1].etat, Etat::EnMarche);
        assert_eq!(k[0].symbole, Symbole::Chef);
        assert_eq!(k[2].symbole, Symbole::Mitrailleur);
        assert_eq!(k[3].symbole, Symbole::Roues);
        assert_eq!((k[3].carburant, k[3].passagers), (Some(100), Some(3)));
        assert_eq!(Symbole::unite(&c, 2), Symbole::Chenilles);
    }

    #[test]
    fn ordre_en_cours_et_durees() {
        let c = catalogue();
        let mut unites = vec![u(0, 0, [0.0, 0.0]), u(1, 1, [2.0, 0.0])];
        assert_eq!(ordre_en_cours(&sel(&[0, 1]), &unites, &[], Some(&c), &BTreeMap::new()), Some(OrdreEnCours::Tenir));
        let but = BREST.offset([421.0, 0.0]);
        unites[0].but = Some(but);
        unites[1].but = Some(but.offset([3.0, 0.0]));
        match ordre_en_cours(&sel(&[0, 1]), &unites, &[], Some(&c), &BTreeMap::new()) {
            Some(OrdreEnCours::Rejoindre { distance: d, secondes: Some(s), .. }) => {
                assert!((d - 420.0).abs() < 0.5);
                assert_eq!(duree(s), "≈ 5 min");
                assert_eq!(distance(d), "420 m");
            }
            o => panic!("{o:?}"),
        }
        // Itinéraires réels : la distance et la durée sont celles de la plus longue à arriver.
        let mut its = BTreeMap::new();
        let pret = |depart: Pos, points: Vec<PointItineraire>| ItineraireRecu {
            etat: EtatItineraire::Pret,
            depart,
            points,
            suite: Default::default(),
        };
        let coude = BREST.offset([0.0, 300.0]);
        its.insert(0, pret(unites[0].pos, vec![PointItineraire::new(coude, 2.0), PointItineraire::new(but, 1.0)]));
        match ordre_en_cours(&sel(&[0, 1]), &unites, &[], Some(&c), &its) {
            Some(OrdreEnCours::Rejoindre { route: Route::Droite, .. }) => {}
            o => panic!("{o:?}"),
        }
        its.insert(1, pret(unites[1].pos, vec![PointItineraire::new(but.offset([3.0, 0.0]), 1.0)]));
        match ordre_en_cours(&sel(&[0, 1]), &unites, &[], Some(&c), &its) {
            Some(OrdreEnCours::Rejoindre { distance: d, secondes: Some(s), route: Route::Reelle(r), .. }) => {
                let l = 300.0 + 421.0_f32.hypot(300.0);
                assert!((d - l).abs() < 0.5, "{d}");
                assert!((s - (150.0 + 421.0_f32.hypot(300.0))).abs() < 0.5, "{s}");
                assert_eq!(r.trace.len(), 3);
            }
            o => panic!("{o:?}"),
        }
        unites[1].but = Some(BREST.offset([0.0, 900.0]));
        assert_eq!(ordre_en_cours(&sel(&[0, 1]), &unites, &[], Some(&c), &BTreeMap::new()), Some(OrdreEnCours::Divers));
        assert_eq!(distance(1234.0), "1,2 km");
        assert_eq!(distance(38_400.0), "38 km");
        assert_eq!(duree(4_800.0), "≈ 1 h 20");
    }

    #[test]
    fn un_avion_de_transport_charge_mais_ne_ravitaille_pas() {
        let mut x = contenu();
        let mut a400m = x.aeronefs[0].clone();
        a400m.id = "a400m".into();
        a400m.fret = Some(beta1_common::catalogue::Fret {
            masse: 37_000.0,
            volume: 340_000.0,
            citerne: 0.0,
            debit: 33.0,
            levage: 0.0,
        });
        // Identifiants triés : l'A400M passe devant le NH90 (genre 0, le NH90 devient 1).
        x.aeronefs.insert(0, a400m);
        let c = Catalogue::new(x).unwrap();
        let avion = |numero, genre| AeronefVue {
            numero,
            genre,
            pos: Pos { tile: beta1_common::geo::TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] },
            hauteur: 0,
            cap: 0,
            phase: PhaseVol::Pose,
            carburant: 255,
            passagers: 0,
            but: None,
            patrouille: None,
            emport: 0,
            chargement: 0,
            frappe: None,
            emplacement: None,
            pont: None,
            munitions: 0,
            fret: None,
        };
        let aeronefs = [avion(7, 1), avion(8, 0)];
        // Le NH90 (sans fret) n'en est pas ; l'A400M, si.
        assert_eq!(porteurs_fret(&sel(&[7, 8]), &[], &aeronefs, Some(&c)), vec![8]);
        assert_eq!(possible(Ordre::Charger, &sel(&[8]), &[], &aeronefs, Some(&c)), Ok(()));
        assert!(possible(Ordre::Charger, &sel(&[7]), &[], &aeronefs, Some(&c)).is_err());
        assert!(possible(Ordre::Ravitailler, &sel(&[8]), &[], &aeronefs, Some(&c)).is_err());
    }

    #[test]
    fn ordres_possibles() {
        let c = catalogue();
        let mut unites = vec![u(0, 1, [0.0, 0.0])];
        let s = sel(&[0]);
        assert_eq!(possible(Ordre::Tenir, &s, &unites, &[], Some(&c)), Ok(()));
        assert!(possible(Ordre::Embarquer, &s, &unites, &[], Some(&c)).is_err());
        assert!(possible(Ordre::Debarquer, &s, &unites, &[], Some(&c)).is_err());
        let vbci = UniteVue {
            vehicule: Some(EtatVehicule { carburant: 255, passagers: 2, perte: 0, attelage: Attelage::Libre }),
            ..u(9, 4, [100.0, 0.0])
        };
        unites.push(vbci);
        assert_eq!(possible(Ordre::Embarquer, &s, &unites, &[], Some(&c)), Ok(()));
        // Le Leclerc n'a pas de places ; un VBCI trop loin ne compte pas.
        unites[1] = UniteVue { genre: 2, ..vbci };
        assert!(possible(Ordre::Embarquer, &s, &unites, &[], Some(&c)).is_err());
        unites[1] = UniteVue { pos: BREST.offset([900.0, 0.0]), ..vbci };
        assert!(possible(Ordre::Embarquer, &s, &unites, &[], Some(&c)).is_err());
        assert_eq!(possible(Ordre::Debarquer, &sel(&[9]), &unites, &[], Some(&c)), Ok(()));
        assert!(possible(Ordre::Tenir, &sel(&[]), &unites, &[], Some(&c)).is_err());
    }

    #[test]
    fn charger_destination_et_cargaison() {
        let c = catalogue();
        let t = Textes::new(&c);
        // 5 : un véhicule à fret (vtl) ; 4 : un VBCI.
        let unites = [u(1, 4, [0.0, 0.0]), u(2, 5, [10.0, 0.0])];
        assert!(possible(Ordre::Charger, &sel(&[1]), &unites, &[], Some(&c)).is_err());
        assert_eq!(possible(Ordre::Charger, &sel(&[1, 2]), &unites, &[], Some(&c)), Ok(()));
        assert_eq!(vehicules_fret(&sel(&[1, 2]), &unites, Some(&c)), vec![2]);
        let o = unites[0].pos;
        let depots = [DepotVue {
            numero: 3,
            pos: o.offset([200.0, 0.0]),
            rayon: 600.0,
            stocks: vec![(0, 900.0)],
            emballes: vec![],
            conteneurs: vec![],
            mairie: false,
            ferme: false,
            ruine: None,
            navire: None,
            fosse: None,
        }];
        let cibles = [(1, o)];
        assert_eq!(destination(o.offset([1.0, 0.0]), &depots, &cibles, 4.0), Destination::Unite(1));
        assert_eq!(destination(o.offset([190.0, 0.0]), &depots, &cibles, 4.0), Destination::Depot(3));
        let p = o.offset([100.0, 0.0]);
        assert_eq!(destination(p, &depots, &cibles, 4.0), Destination::Point(p));
        let mut cargaisons = BTreeMap::new();
        let porte = |numero, lots| CargaisonVue { numero, lots, emballes: vec![], conteneurs: vec![] };
        assert_eq!(cargaison(&[2], &cargaisons, Some(&c), &t), None, "pas encore reçue");
        cargaisons.insert(2, porte(2, vec![]));
        assert_eq!(cargaison(&[2], &cargaisons, Some(&c), &t), Some(vec![]), "vide");
        cargaisons.insert(2, porte(2, vec![(0, 4_000.0)]));
        cargaisons.insert(6, porte(6, vec![(0, 500.5)]));
        assert_eq!(
            cargaison(&[2, 6], &cargaisons, Some(&c), &t),
            Some(vec![("ressource-f-34".to_owned(), "4\u{202f}501 L".to_owned())]),
            "total par ressource, nom par le texte (absent ici : sa clé)"
        );
    }

    #[test]
    fn symboles_en_pixels() {
        for s in [
            Symbole::Infanterie,
            Symbole::Chef,
            Symbole::Mitrailleur,
            Symbole::Chenilles,
            Symbole::Roues,
            Symbole::Helicoptere,
            Symbole::Avion,
            Symbole::Drone,
        ] {
            let px = pixels(s, 40, 28);
            assert_eq!(px.len(), 40 * 28 * 4);
            // Coin : cadre ; centre du fond : couleur amie ou trait du signe.
            assert_eq!(px[0..4], TRAIT);
            let traits = px.chunks(4).filter(|p| *p == TRAIT).count();
            assert!(traits > 2 * (40 + 28) * 2, "{s:?} sans signe");
        }
    }

    #[test]
    fn sante_resumee_et_decontaminer() {
        use beta1_common::protocol::{S_GRAVE, S_INAPTE, S_MALADE, SanteVue};
        let c = catalogue();
        let mut a = u(0, 0, [0.0, 0.0]);
        let mut b = u(1, 0, [2.0, 0.0]);
        a.sante = Some(SanteVue { moral: 255, fatigue: 0, etat: S_MALADE, ..SanteVue::default() });
        b.sante = Some(SanteVue { moral: 102, fatigue: 255, etat: S_GRAVE | S_INAPTE, ..SanteVue::default() });
        let unites = vec![a, b];
        let r = sante(&sel(&[0, 1]), &unites).unwrap();
        // Moral moyen : (100 % + 40 %) / 2 = 70 % ; fatigue : 50 %.
        assert_eq!(r.jauges[0], ("Moral", 70, false));
        assert_eq!(r.jauges[1], ("Fatigue", 50, true));
        assert_eq!(r.etats, vec![("blessé grave", 1), ("malade", 1), ("inapte", 1)]);
        assert!(sante(&sel(&[7]), &unites).is_none());
        // Seuls des fantassins décontaminent.
        assert!(possible(Ordre::Decontaminer, &sel(&[0]), &unites, &[], Some(&c)).is_ok());
        let vehicule = vec![UniteVue {
            vehicule: Some(EtatVehicule { carburant: 255, passagers: 0, perte: 0, attelage: Attelage::Libre }),
            ..u(9, 0, [0.0, 0.0])
        }];
        assert!(possible(Ordre::Decontaminer, &sel(&[9]), &vehicule, &[], Some(&c)).is_err());
    }
}
