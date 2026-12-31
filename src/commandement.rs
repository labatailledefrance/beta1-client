//! Affichage Commandement (logique pure, testée en natif) : cartes de la
//! sélection par type, ordre en cours, ordres possibles et pourquoi un ordre
//! ne l'est pas, symboles APP-6 simplifiés rendus en pixels.
//!
//! Le panneau se lit comme un `kubectl get` groupé : une ligne (ici une
//! carte) par type d'unité, avec le compte et l'état agrégé ; le détail par
//! unité ne sert qu'à l'état (mordue, en marche).

use std::collections::BTreeMap;

use beta1_common::affichage::Affichage;
use beta1_common::catalogue::{Catalogue, TypeArme};
use beta1_common::geo::Pos;
use beta1_common::protocol::{
    AeronefVue, DepotVue, Destination, Forme, MunitionVue, PhaseVol, Sorte, TICKS_PER_SECOND, U_EN_MARCHE, U_MORDUE,
    UniteVue,
};

use crate::cargaison::Ligne;
use crate::itineraires::{ItineraireRecu, Route};
use crate::nombres::{duree, milliers};
use crate::selection::{Selection, phase};
use crate::symboles::Symbole;
use crate::textes::Textes;

pub mod navires;
pub mod trains;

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
    /// Obus éclairant en vol : secondes avant que sa fusée ne s'ouvre (la plus proche de la carte).
    Allumage(u32),
    /// Fusée éclairante qui brûle.
    Eclaire,
}

impl Etat {
    /// État d'une munition en vol, `s` secondes avant d'arriver ; `fusee` : elle éclaire (A-11).
    fn munition(fusee: bool, s: u32) -> Etat {
        match (fusee, s) {
            (false, s) => Etat::Impact(s),
            (true, 0) => Etat::Eclaire,
            (true, s) => Etat::Allumage(s),
        }
    }

    /// De deux munitions, l'état que dit la carte : la prochaine à arriver, avant celles qui brûlent déjà.
    fn prochaine(self, autre: Etat) -> Etat {
        match (self, autre) {
            (Etat::Impact(a), Etat::Impact(b)) => Etat::Impact(a.min(b)),
            (Etat::Allumage(a), Etat::Allumage(b)) => Etat::Allumage(a.min(b)),
            (Etat::Eclaire, x) | (x, _) => x,
        }
    }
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
    /// Véhicules immobilisés, détruits par le souffle d'une explosion (G-05) ; navires avariés, hors de combat.
    pub avaries: [usize; 2],
    /// Ce qu'a perdu de sa barre de vie (sur 255) l'aéronef le plus touché (G-05).
    pub cellule: u8,
    /// Tireurs d'une arme servie à deux sans second à côté d'eux ([`sans_second`]).
    pub seuls: usize,
    /// Numéros des unités de la carte (clic : ne garder qu'elles).
    pub numeros: Vec<u32>,
    /// Munitions moyennes (%) par arme : (nom de l'arme, pourcentage).
    pub armes: Vec<(String, u8)>,
    /// Cargaison des véhicules à fret de la carte, en arbre (D-05) ; `None` : pas de véhicule à fret (ou
    /// cargaison pas encore reçue) ; vide : rien à bord.
    pub cargaison: Option<Vec<Ligne>>,
    /// Membres entrés dans un bâtiment et zombies entrés avec eux (B-02) ; `None` : aucun dedans.
    pub abri: Option<(usize, u32)>,
    /// Temps de vol (s) avant l'entretien de celui qui en est le plus près ; `None` : aucun n'en demande.
    pub entretien: Option<f32>,
}

impl Carte {
    /// Carte sans personne encore ([`Carte::compter`]).
    pub fn new(cle: (u8, u16), nom: String, symbole: Symbole, etat: Etat) -> Carte {
        Carte {
            cle,
            nom,
            symbole,
            nombre: 0,
            mordues: 0,
            etat,
            membres: Vec::new(),
            carburant: None,
            passagers: None,
            avaries: [0; 2],
            cellule: 0,
            seuls: 0,
            numeros: Vec::new(),
            armes: Vec::new(),
            cargaison: None,
            abri: None,
            entretien: None,
        }
    }

    /// Compte l'unité `numero`, `mordue` ou non.
    fn compter(&mut self, numero: u32, mordue: bool) {
        self.nombre += 1;
        self.mordues += usize::from(mordue);
        self.membres.push(mordue);
        self.numeros.push(numero);
    }

    /// Compte ce que le souffle a fait à l'un d'eux : `perte`, sur 255, de sa barre de vie.
    fn avarier(&mut self, perte: u8) {
        self.avaries[1] += usize::from(perte == u8::MAX);
        self.avaries[0] += usize::from((beta1_common::catalogue::IMMOBILISE..u8::MAX).contains(&perte));
    }

    /// Sa ligne de détail : carburant, passagers, cellule et entretien d'un aéronef, véhicules et navires touchés par le souffle
    /// d'une explosion (G-05), tireurs sans second (D-02) ; `None` sans rien à dire.
    pub fn detail(&self) -> Option<String> {
        let mut d = Vec::new();
        if let Some(cb) = self.carburant {
            d.push(format!("carburant {cb} %"));
        }
        if let Some(pa) = self.passagers {
            d.push(format!("{pa} à bord"));
        }
        d.extend(crate::cellules::phrase(self.cellule));
        if let Some(s) = self.entretien {
            d.push(crate::entretien::phrase(s));
        }
        let mots = match self.symbole {
            Symbole::Navire => [("avarié", "avariés"), ("hors de combat", "hors de combat")],
            _ => [("immobilisé", "immobilisés"), ("détruit", "détruits")],
        };
        let touches = mots.into_iter().zip(self.avaries).filter(|(_, n)| *n > 0);
        d.extend(touches.map(|((un, plusieurs), n)| format!("{n} {}", if n > 1 { plusieurs } else { un })));
        match self.seuls {
            0 => {}
            _ if self.nombre == 1 => d.push("sans second".to_owned()),
            n => d.push(format!("{n} sans second")),
        }
        (!d.is_empty()).then(|| d.join(" · "))
    }
}

/// Rayon d'une zone à bâtir, à approvisionner ou à décontaminer (m) : celui du serveur.
pub const RAYON_ZONE: f32 = 60.0;
/// Cartes des unités choisies de loin (`lointaines`, sur la carte ou le globe), connues
/// par leur seule position : par sorte et par type, « hors de vue ».
pub fn cartes_lointaines(
    lointaines: &[u32],
    positions: &[beta1_common::protocol::PositionVue],
    (c, a): (Option<&Catalogue>, Option<&Affichage>),
    textes: &Textes,
) -> Vec<Carte> {
    let mut par: BTreeMap<(u8, u16), Carte> = BTreeMap::new();
    for p in positions.iter().filter(|p| lointaines.binary_search(&p.numero).is_ok()) {
        let cle = (4 + p.sorte as u8, p.genre);
        let nom = match (p.sorte, c) {
            (Sorte::Unite, Some(c)) => textes.nom_unite(c, p.genre),
            (Sorte::Aeronef, Some(c)) => textes.nom_aeronef(c, p.genre),
            (Sorte::Navire, Some(c)) => textes.nom_navire(c, p.genre),
            (Sorte::Train, Some(c)) => textes.nom_train(c, p.genre),
            (_, None) => format!("unité {}", p.genre),
        };
        let etat = Etat::Vol("hors de vue");
        let carte = par.entry(cle).or_insert_with(|| Carte::new(cle, nom, crate::positions::symbole(c, a, p), etat));
        carte.compter(p.numero, false);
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
    (c, affichage): (Option<&Catalogue>, Option<&Affichage>),
    textes: &Textes,
) -> Vec<Carte> {
    let mut par: BTreeMap<(u8, u16), Carte> = BTreeMap::new();
    let mut munitions: BTreeMap<(u8, u16), Vec<(String, u8)>> = BTreeMap::new();
    for u in unites.iter().filter(|u| sel.0.contains(&u.numero)) {
        let cle = (u8::from(u.vehicule.is_some()), u.genre);
        let carte = par.entry(cle).or_insert_with(|| {
            let nom = c.map_or_else(|| format!("unité {}", u.genre), |c| textes.nom_unite(c, u.genre));
            Carte::new(cle, nom, Symbole::unite(c, affichage, u.genre), Etat::Arret)
        });
        carte.compter(u.numero, u.drapeaux & U_MORDUE != 0);
        carte.seuls += usize::from(sans_second(c, u));
        if u.drapeaux & U_EN_MARCHE != 0 {
            carte.etat = Etat::EnMarche;
        }
        if let Some(e) = u.vehicule {
            carte.carburant = Some(moyenne(carte.carburant, carte.nombre, pourcent(e.carburant)));
            *carte.passagers.get_or_insert(0) += u32::from(e.passagers);
            carte.avarier(e.perte);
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
        let carte = par.entry(cle).or_insert_with(|| {
            let nom = c.map_or_else(|| format!("aéronef {}", a.genre), |c| textes.nom_aeronef(c, a.genre));
            Carte::new(cle, nom, Symbole::aeronef(c, affichage, a.genre), Etat::Vol(etat))
        });
        carte.compter(a.numero, false);
        if a.patrouille.is_some() && a.phase != PhaseVol::Pose {
            carte.etat = Etat::Vol("en patrouille");
        } else if a.phase != PhaseVol::Pose || etat != phase(a.phase) {
            carte.etat = Etat::Vol(etat);
        }
        carte.carburant = Some(moyenne(carte.carburant, carte.nombre, pourcent(a.carburant)));
        *carte.passagers.get_or_insert(0) += u32::from(a.passagers);
        if let Some(s) = crate::entretien::reste(c, a) {
            carte.entretien = Some(carte.entretien.map_or(s, |x| x.min(s)));
        }
        carte.cellule = carte.cellule.max(a.perte);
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
        let fusee = c.and_then(|c| c.bombes().get(usize::from(m.bombe))).is_some_and(|b| b.fusee.is_some());
        let etat = Etat::munition(fusee, u32::from(m.reste).div_ceil(TICKS_PER_SECOND));
        let carte = par.entry(cle).or_insert_with(|| {
            let nom = c.map_or_else(|| format!("bombe {}", m.bombe), |c| textes.nom_bombe(c, m.bombe));
            Carte::new(cle, nom, Symbole::Munition, etat.clone())
        });
        carte.compter(m.numero, false);
        carte.etat = carte.etat.clone().prochaine(etat);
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
    /// Une construction : on se tient autour, dessus ou dessous, sans y entrer. `quoi` : ce qu'elle en fait ; `places` :
    /// combien au plus, 0 sans limite.
    Construction { quoi: &'static str, places: u16 },
}

/// Un occupant, sur une ligne de la fiche.
#[derive(Debug, Clone, PartialEq)]
pub struct Occupant {
    /// Numéro (celui des ordres).
    pub numero: u32,
    /// Sa sorte, et son type dans le catalogue.
    pub genre: (Sorte, u16),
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
            genre: (Sorte::Unite, u.genre),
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
            (PhaseVol::Pose, None) | (PhaseVol::Treuil, _) => (None, true),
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
            genre: (Sorte::Unite, p.genre),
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

/// Le travail d'un aéronef qui n'est ni un but ni un circuit : treuil, fret, navette, héliportage, appontage.
fn travail(a: &AeronefVue) -> Option<(&'static str, &'static str)> {
    use beta1_common::protocol::{EtapeFret, Tournee};
    let au_sol = a.phase == PhaseVol::Pose;
    if let Some(f) = a.fret.filter(|f| f.tournee == Tournee::Heliportage) {
        let quoi = match f.etape {
            EtapeFret::VersDepot => "va se poser sur le pont du navire à vider",
            EtapeFret::Chargement => "sur le pont : une formation à pied embarque",
            EtapeFret::VersDestination => "va déposer ses passagers à terre",
            EtapeFret::Dechargement => "dépose ses passagers, puis retourne au navire",
        };
        return Some(("Héliportage", quoi));
    }
    if let Some(f) = a.fret.filter(|f| f.tournee == Tournee::Rembarquement) {
        let quoi = match f.etape {
            EtapeFret::VersDepot => "va prendre ceux qui attendent à terre",
            EtapeFret::Chargement => "à terre : une formation à pied embarque",
            EtapeFret::VersDestination => "va déposer ses passagers sur le pont du navire",
            EtapeFret::Dechargement => "sur le pont : ses passagers descendent",
        };
        return Some(("Rembarquement", quoi));
    }
    if a.pont.is_some() && !au_sol {
        return Some(("Embarquer", "va se poser sur le pont du navire"));
    }
    match (a.phase, a.charge) {
        (PhaseVol::Treuil, Some(_)) => return Some(("Élingue", "dépose sa charge, puis se pose à l'écart")),
        (PhaseVol::Treuil, None) => return Some(("Treuil", "on y monte et on en descend, un par un")),
        _ => {}
    }
    let f = a.fret?;
    let navette = f.tournee == Tournee::Largage;
    let nom = match f.etape {
        _ if navette => "Navette de largage",
        EtapeFret::VersDepot | EtapeFret::Chargement => "Charger",
        EtapeFret::VersDestination | EtapeFret::Dechargement => "Décharger",
    };
    let quoi = match (f.etape, navette) {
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

/// « 412 m », « 1,2 km », « 38 km », « 6 800 km ».
pub fn distance(m: f32) -> String {
    if m < 1000.0 {
        format!("{} m", (m / 10.0).round() as u32 * 10)
    } else if m < 10_000.0 {
        format!("{} km", virgule(m / 1000.0))
    } else {
        format!("{} km", milliers((m / 1000.0).round() as u64))
    }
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
    /// Chacun dans un véhicule de sa formation.
    Monter,
    Debarquer,
    /// Des avions posés partent tourner autour d'une piste (B-07).
    Decoller,
    /// Des avions sur une piste en service, ou des aéronefs sur un pont d'envol (B-07).
    SePoser,
    Patrouiller,
    Frapper,
    MissionDeFeu,
    Larguer,
    Charger,
    Decharger,
    Ravitailler,
    Approvisionner,
    Decontaminer,
    Securiser,
    Transborder,
}

impl Ordre {
    pub const TOUS: [Ordre; 18] = [
        Ordre::Rejoindre,
        Ordre::Tenir,
        Ordre::Embarquer,
        Ordre::Monter,
        Ordre::Debarquer,
        Ordre::Decoller,
        Ordre::SePoser,
        Ordre::Patrouiller,
        Ordre::Frapper,
        Ordre::MissionDeFeu,
        Ordre::Larguer,
        Ordre::Charger,
        Ordre::Decharger,
        Ordre::Ravitailler,
        Ordre::Approvisionner,
        Ordre::Decontaminer,
        Ordre::Securiser,
        Ordre::Transborder,
    ];

    pub fn nom(self) -> &'static str {
        match self {
            Ordre::Rejoindre => "Rejoindre",
            Ordre::Tenir => "Tenir",
            Ordre::Embarquer => "Embarquer",
            Ordre::Monter => "Monter",
            Ordre::Debarquer => "Débarquer",
            Ordre::Decoller => "Décoller",
            Ordre::SePoser => "Se poser",
            Ordre::Patrouiller => "Patrouiller",
            Ordre::Frapper => "Frapper",
            Ordre::MissionDeFeu => "Mission de feu",
            Ordre::Larguer => "Larguer",
            Ordre::Charger => "Charger",
            Ordre::Decharger => "Décharger",
            Ordre::Ravitailler => "Ravitailler",
            Ordre::Approvisionner => "Approvisionner",
            Ordre::Decontaminer => "Décontaminer",
            Ordre::Securiser => "Sécuriser",
            Ordre::Transborder => "Navette",
        }
    }

    /// Icône (`icones/ordres/<icone>.png` de la publication d'assets).
    pub fn icone(self) -> &'static str {
        match self {
            Ordre::Rejoindre => "deplacer",
            Ordre::Tenir => "tenir",
            Ordre::Embarquer | Ordre::Monter => "embarquer",
            Ordre::Debarquer => "debarquer",
            Ordre::Decoller => "vol-stationnaire",
            Ordre::SePoser => "se-poser",
            Ordre::Patrouiller => "patrouille-cercle",
            Ordre::Frapper => "axe-de-frappe",
            Ordre::MissionDeFeu => "mission-de-feu",
            Ordre::Larguer => "axe-de-largage",
            Ordre::Charger => "charger",
            Ordre::Decharger => "decharger",
            Ordre::Ravitailler => "ravitailler-groupe",
            Ordre::Approvisionner => "approvisionner-chantiers",
            Ordre::Decontaminer => "decontaminer",
            Ordre::Securiser => "securiser",
            Ordre::Transborder => "navette",
        }
    }

    /// Touche ou geste.
    pub fn touche(self) -> &'static str {
        match self {
            Ordre::Rejoindre | Ordre::Embarquer | Ordre::SePoser | Ordre::Approvisionner | Ordre::Transborder => {
                "clic dr."
            }
            Ordre::Decoller => "2 clics",
            Ordre::Tenir => "T",
            Ordre::Monter => "I",
            Ordre::Debarquer => "B",
            Ordre::Patrouiller => "P",
            Ordre::Frapper => "F",
            Ordre::MissionDeFeu => "G",
            Ordre::Larguer => "L",
            Ordre::Charger => "C",
            Ordre::Decharger => "O",
            Ordre::Ravitailler => "V",
            Ordre::Decontaminer => "X",
            Ordre::Securiser => "U",
        }
    }
}

/// Le type `genre` a-t-il du fret (véhicule logistique) ?
pub fn a_fret(c: Option<&Catalogue>, genre: u16) -> bool {
    c.and_then(|c| c.unites().get(usize::from(genre)))
        .is_some_and(|t| t.vehicule.as_ref().is_some_and(|v| v.fret.is_some()))
}

/// Le type `genre` a-t-il une arme comme le veut `est` ?
fn a_une_arme(c: Option<&Catalogue>, genre: u16, est: impl Fn(&TypeArme) -> bool) -> bool {
    let Some((c, t)) = c.and_then(|c| Some((c, c.unites().get(usize::from(genre))?))) else { return false };
    t.armes.iter().filter_map(|d| c.armes().get(usize::from(d.arme.0))).any(est)
}

/// Tireur à pied d'une arme servie à deux (D-02), sans second à côté de lui : il recharge plus lentement, ou touche moins.
fn sans_second(c: Option<&Catalogue>, u: &UniteVue) -> bool {
    let Some((c, t)) = c.and_then(|c| Some((c, c.unites().get(usize::from(u.genre))?))) else { return false };
    let servie = |a: beta1_common::catalogue::IdArme| c.arme(a).is_some_and(|a| a.servie.is_some());
    !u.secondee && t.vehicule.is_none() && t.armes.iter().any(|d| !d.a_passer && servie(d.arme))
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

/// L'aéronef `a` porte du fret (avion de transport), et sa soute est libre de ce qui l'en empêche.
fn aeronef_a_fret(c: Option<&Catalogue>, a: &AeronefVue) -> bool {
    let t = c.and_then(|c| c.aeronefs().get(usize::from(a.genre)));
    t.is_some_and(|t| t.fret.is_some() && crate::selection::transporte(t, a))
}

/// Porteurs de fret de la sélection, par numéro : véhicules à fret et avions de transport,
/// ceux qui exécutent `Charger`.
pub fn porteurs_fret(sel: &Selection, unites: &[UniteVue], aeronefs: &[AeronefVue], c: Option<&Catalogue>) -> Vec<u32> {
    let mut v = vehicules_fret(sel, unites, c);
    v.extend(aeronefs.iter().filter(|a| sel.0.contains(&a.numero) && aeronef_a_fret(c, a)).map(|a| a.numero));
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
    let choisies = || unites.iter().filter(|u| sel.0.contains(&u.numero));
    let choisis = || aeronefs.iter().filter(|a| sel.0.contains(&a.numero));
    // Une munition en vol ne reçoit pas d'ordre : il faut au moins une unité ou un aéronef.
    exiger(choisies().next().is_some() || choisis().next().is_some(), "Une munition en vol ne reçoit pas d'ordre.")?;
    match o {
        Ordre::Rejoindre | Ordre::Tenir => Ok(()),
        Ordre::Embarquer => embarquement_possible(sel, unites, aeronefs, c),
        Ordre::Monter => exiger(
            choisies().any(|u| u.vehicule.is_none()),
            "Personne à pied dans la sélection : seuls des hommes à pied montent dans leurs véhicules.",
        ),
        Ordre::SePoser => {
            exiger(choisis().next().is_some(), "Aucun aéronef choisi : seuls des avions et des hélicoptères se posent.")
        }
        Ordre::Decoller => {
            let avions = || choisis().filter(|a| crate::selection::avion(c, a.genre));
            exiger(
                avions().next().is_some(),
                "Aucun avion choisi : un hélicoptère décolle de lui-même au premier ordre de vol.",
            )?;
            exiger(avions().any(|a| a.phase == PhaseVol::Pose), "Les avions choisis volent déjà.")
        }
        Ordre::Patrouiller => exiger(
            choisis().next().is_some(),
            "Un circuit, pour les aéronefs. Au sol et en mer : Maj + clic droit à chaque point, puis sur le premier.",
        ),
        Ordre::Charger => exiger(
            !porteurs_fret(sel, unites, aeronefs, c).is_empty(),
            "Aucun véhicule logistique ni avion de transport choisi : seuls eux chargent du fret.",
        ),
        Ordre::Decharger => exiger(
            !porteurs_fret(sel, unites, aeronefs, c).is_empty(),
            "Aucun véhicule logistique ni avion de transport choisi : seuls eux portent du fret.",
        ),
        Ordre::Decontaminer => exiger(
            choisies().any(|u| u.vehicule.is_none()),
            "Seuls des fantassins décontaminent : ils ramassent les corps et les mettent en tas.",
        ),
        // Comme le serveur : une lance à eau ou une pièce d'artillerie ne va pas chercher des zombies.
        Ordre::Securiser => exiger(
            choisies().any(|u| a_une_arme(c, u.genre, |a| a.indirect.is_none() && a.portee_errants > 0.0)),
            "Aucune unité choisie n'est armée pour chercher des zombies : ni l'artillerie ni les aéronefs.",
        ),
        Ordre::Approvisionner => exiger(
            !vehicules_fret(sel, unites, c).is_empty(),
            "Aucun véhicule logistique choisi : seul un véhicule à fret approvisionne des chantiers.",
        ),
        Ordre::Ravitailler => exiger(
            !vehicules_fret(sel, unites, c).is_empty(),
            "Aucun véhicule logistique choisi : seul un véhicule à fret ravitaille un groupe.",
        ),
        Ordre::Frapper => {
            let armes = || choisis().filter(|a| bombardier(c, a));
            exiger(
                armes().next().is_some(),
                "Aucun aéronef choisi n'a de bombes, de roquettes, de missiles ni d'eau à bord.",
            )?;
            exiger(
                !armes().all(|a| arme_nucleaire(c, a)),
                "Arme nucléaire : « Frappe nucléaire » dans son panneau d'armement (vote des joueurs).",
            )
        }
        Ordre::MissionDeFeu => exiger(
            choisies().any(|u| a_une_arme(c, u.genre, |a| a.indirect.is_some())),
            "Ni pièce d'artillerie ni frégate choisie : seules elles tirent une mission de feu.",
        ),
        Ordre::Larguer => {
            exiger(choisis().any(|a| largueur(c, a.genre)), "Aucun avion choisi ne largue de fret ni de parachutistes.")
        }
        Ordre::Debarquer => exiger(
            choisies().any(|u| u.vehicule.is_some_and(|e| e.passagers > 0)) || choisis().any(|a| a.passagers > 0),
            "Aucun véhicule ni aéronef choisi n'a de passagers.",
        ),
        // Les navires ne sont pas dans ces listes : l'interface l'accorde aux engins ([`engins`]), et la mission de
        // feu à ceux qui ont un canon ([`crate::soutes::canons`]).
        // Un avion qui largue du fret, lui, en fait une navette de largage ; un hélicoptère de transport vide un navire.
        Ordre::Transborder => exiger(
            choisis().any(|a| largueur(c, a.genre)) || !navires::heliporteurs(sel, aeronefs, c).is_empty(),
            "Ni engin de débarquement, ni avion ou hélicoptère de transport choisi : seuls eux font la navette.",
        ),
    }
}

/// `sinon` dit pourquoi, si la condition manque.
fn exiger(condition: bool, sinon: &'static str) -> Result<(), &'static str> {
    if condition { Ok(()) } else { Err(sinon) }
}

/// Des soldats choisis ont à leur portée de quoi monter à bord : un véhicule à l'arrêt ou un aéronef posé, avec des places.
fn embarquement_possible(
    sel: &Selection,
    unites: &[UniteVue],
    aeronefs: &[AeronefVue],
    c: Option<&Catalogue>,
) -> Result<(), &'static str> {
    exiger(
        unites.iter().any(|u| sel.0.contains(&u.numero) && u.vehicule.is_none()),
        "Un véhicule ne monte à bord que d'un navire à quai, dans un port tenu, ou au mouillage avec des engins de débarquement, d'un train en gare ou d'un aéronef posé dont la soute ou l'élingue le prend.",
    )?;
    let centre = centre(sel, unites, aeronefs).ok_or("Aucune unité choisie.")?;
    let a_portee = |p: Pos| p.distance(centre) <= PORTEE_EMBARQUER;
    let vehicule = |u: &UniteVue| {
        u.vehicule.is_some() && u.drapeaux & U_EN_MARCHE == 0 && crate::selection::a_des_places(c, u) && a_portee(u.pos)
    };
    exiger(
        unites.iter().any(vehicule) || aeronefs.iter().any(|a| crate::selection::on_y_monte(c, a) && a_portee(a.pos)),
        "Aucun véhicule ni aéronef à l'arrêt, avec des places, à portée de la sélection, ni navire à quai.",
    )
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
        Symbole::Train => {
            // Deux voitures sur leur rail, un trait d'attelage entre elles.
            let (g, d) = (l as i32 / 5, x1 - l as i32 / 5);
            ligne((g - 3, cy + 6), (d + 3, cy + 6));
            for (a, b) in [(g, cx - 2), (cx + 2, d)] {
                ligne((a, cy - 4), (b, cy - 4));
                ligne((a, cy + 3), (b, cy + 3));
                ligne((a, cy - 4), (a, cy + 3));
                ligne((b, cy - 4), (b, cy + 3));
            }
            ligne((cx - 2, cy + 1), (cx + 2, cy + 1));
        }
    }
    px
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::affichage::GenreModele;
    use beta1_common::affichage::signes::{Signe, SigneDeType};
    use beta1_common::catalogue::{
        ClasseItineraire, Contenu, IdItineraire, Motorisation, Textes as Source, TypeAeronef, TypeUnite,
    };
    use beta1_common::geo::TileId;
    use beta1_common::protocol::{Attelage, EtatItineraire, EtatVehicule, NavireVue, PointItineraire};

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
            secondee: false,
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
            mecanicien: None,
            respirateur: false,
            commandement: 0.0,
            ravitaillement: 0.0,
            civil: false,
            guidage: 0.0,
            reconnaissance: 0.0,
            experience: 0.0,
            inventaire: None,
            vue_de_nuit: None,
            optique: false,
            abri: beta1_common::catalogue::Abri { menace: 1.0, rayon_menace: 60.0, pertes: 0.5, portee: 150.0 },
        };
        let vehicule = |id: &str, places, iti| TypeUnite {
            vitesse_marche: 10.0,
            vitesse_course: 15.0,
            vehicule: Some(Motorisation {
                places,
                conducteur: false,
                soins: false,
                ouvert: None,
                tireurs: 0,
                carburant: beta1_common::catalogue::IdRessource(0),
                secours: None,
                reservoir: 500.0,
                consommation: 0.0007,
                debit_plein: 1.7,
                portee_bruit: 1000.0,
                ecart: 12.0,
                longueur: 7.6,
                largeur: 3.0,
                masse: 25_000.0,
                vitesse_tourelle: 0.0,
                seuil_alerte: 0.2,
                souffle: [15.0, 40.0],
                gue: 1.0,
                fret: None,
                depannage: None,
                travaux: None,
                dotation: vec![],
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
                feu: 0.0,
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
                secours: None,
                reservoir: 2500.0,
                consommation: 0.18,
                debit_plein: 6.7,
                portee_bruit: 2000.0,
                voilure_fixe: None,
                chargements: Vec::new(),
                fret: None,
                largage: None,
                soute: None,
                treuil: None,
                elingue: None,
                heliportage: None,
                saut: None,
                ejection: None,
                entretien: None,
                ravitailleur: None,
                perche: false,
                catapulte: false,
                ecopage: None,
                guidage: 0.0,
                plafond: 0.0,
                reconnaissance: 0.0,
                armes: vec![],
                vue_de_nuit: None,
                souffle: [1.5, 3.0],
                reparation: beta1_common::catalogue::Reparation { cout: vec![], duree: 14_400.0 },
            }],
            textes: vec![Source {
                module: "base".into(),
                chemin: "locales/fr/base.ftl".into(),
                source: "unite-chef-de-groupe = Chef de groupe\nunite-fusilier = Fusilier\nunite-mitrailleur = Mitrailleur\nunite-vbci = VBCI\nunite-leclerc = Leclerc\naeronef-nh90-caiman-tth = NH90 Caïman\n".into(),
            }],
            ..Default::default()
        }
    }

    /// Catalogue d'essai avec un engin de débarquement (0) et un ferry (1).
    pub(crate) fn avec_navires() -> Catalogue {
        Catalogue::new(contenu_naval()).unwrap()
    }

    /// Le même, dont le NH90 fait l'héliportage ; le ferry a un pont d'envol, ou non.
    pub(crate) fn avec_heliportage(pont: bool) -> Catalogue {
        let mut c = contenu_naval();
        c.aeronefs[0].heliportage = Some(beta1_common::catalogue::Heliportage { chargement: 90.0 });
        let envol = beta1_common::catalogue::PontEnvol { hauteur: 15.0, spots: vec![[0.0, 0.0]], avions: false };
        c.navires[1].pont = pont.then_some(envol);
        Catalogue::new(c).unwrap()
    }

    /// Le même, dont le ferry a des cales.
    pub(crate) fn avec_cales() -> Catalogue {
        let mut c = contenu_naval();
        c.navires[1].charge = 2_000_000.0;
        Catalogue::new(c).unwrap()
    }

    fn contenu_naval() -> Contenu {
        let mut c = contenu();
        let navire = |id: &str, embarcation, longueur| beta1_common::catalogue::TypeNavire {
            id: id.into(),
            vitesse: 9.0,
            virage: 0.1,
            tirant_eau: 1.3,
            longueur,
            largeur: 12.0,
            passagers: 100,
            colons: if embarcation { 0 } else { 100 },
            vehicules: 2,
            embarcations: 0,
            lits: 0,
            embarcation,
            portee_bruit: 0.0,
            chargement: 0.0,
            charge: 0.0,
            cargaison: beta1_common::catalogue::Cargaison::Mixte,
            mer: 0.0,
            pont: None,
            propulsion: None,
            canon: None,
            armes: Vec::new(),
            hauteur_tir: 0.0,
            ravitailleur: None,
            souffle: [10.0, 30.0],
            allure_avarie: 0.5,
            reparation: beta1_common::catalogue::Reparation { cout: Vec::new(), duree: 60.0 },
        };
        c.navires = vec![navire("eda-r", true, 30.0), navire("ferry", false, 185.0)];
        c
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
            convoi: None,
            perte: 0,
        }
    }

    fn catalogue() -> Catalogue {
        Catalogue::new(contenu()).unwrap()
    }

    pub(crate) fn sel(n: &[u32]) -> Selection {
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
        // Des obus éclairants : ce qui reste avant que le prochain ne s'ouvre, puis ils éclairent.
        let c = crate::state::tests::catalogue_artillerie();
        let fusee = |numero, reste| MunitionVue { bombe: 1, ..m(numero, reste) };
        let etat = |v: &[MunitionVue]| cartes_munitions(&sel(&[7]), v, Some(&c), &t)[0].etat.clone();
        assert_eq!(etat(&[fusee(30, 0), fusee(31, 100), fusee(32, 300)]), Etat::Allumage(5));
        assert_eq!(etat(&[fusee(30, 0), fusee(31, 0)]), Etat::Eclaire);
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
            vehicule: Some(EtatVehicule {
                carburant: 255,
                passagers: 2,
                perte: 0,
                attelage: Attelage::Libre,
                sans_conducteur: false,
            }),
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
            vehicule: Some(EtatVehicule {
                carburant: 255,
                passagers: 0,
                perte: 0,
                attelage: Attelage::Libre,
                sans_conducteur: false,
            }),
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
            potentiel: 255,
            perte: 0,
            fret: None,
            charge: None,
        };
        passagers.insert(20, vec![p(6, 1, 0)]);
        let fiche = |a: AeronefVue| fiche_vehicule(&sel(&[20]), &[], &[a], &passagers, Some(&c), &t).unwrap();
        let f = fiche(nh90);
        assert_eq!((f.occupants.len(), f.bloque, f.tous), (1, None, true));
        let f = fiche(AeronefVue { pont: Some(3), ..nh90 });
        assert!(f.bloque.is_some() && f.tous);
        let f = fiche(AeronefVue { phase: PhaseVol::Treuil, ..nh90 });
        assert_eq!((f.bloque, f.tous), (None, true));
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
            vehicule: Some(EtatVehicule {
                carburant: 255,
                passagers: 3,
                perte: 0,
                attelage: Attelage::Libre,
                sans_conducteur: false,
            }),
            ..u(9, 4, [20.0, 0.0])
        });
        let signe = |id: &str, signe| SigneDeType { genre: GenreModele::Unite, id: id.into(), signe };
        let signes = vec![signe("chef-de-groupe", Signe::Chef), signe("mitrailleur", Signe::Mitrailleur)];
        let a = crate::batiments::tests::affichage().contenu().clone();
        let a = Affichage::new(beta1_common::affichage::Contenu { signes, ..a }).unwrap_or_else(|_| panic!());
        let k = cartes(&sel(&[0, 1, 2, 3, 9]), &unites, &[], (Some(&c), Some(&a)), &t);
        let noms: Vec<(&str, usize)> = k.iter().map(|k| (k.nom.as_str(), k.nombre)).collect();
        assert_eq!(noms, [("Chef de groupe", 1), ("Fusilier", 2), ("Mitrailleur", 1), ("VBCI", 1)]);
        assert_eq!(k[1].mordues, 1);
        assert_eq!(k[1].membres, [false, true]);
        assert_eq!(k[1].etat, Etat::EnMarche);
        assert_eq!(k[0].symbole, Symbole::Chef);
        assert_eq!(k[2].symbole, Symbole::Mitrailleur);
        assert_eq!(k[3].symbole, Symbole::Roues);
        assert_eq!((k[3].carburant, k[3].passagers), (Some(100), Some(3)));
        assert_eq!(Symbole::unite(Some(&c), None, 2), Symbole::Chenilles);
        assert_eq!(Symbole::unite(Some(&c), None, 0), Symbole::Infanterie, "sans signe dans les données");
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
        assert_eq!(distance(6_812_000.0), "6\u{202f}812 km");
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
            potentiel: 255,
            perte: 0,
            fret: None,
            charge: None,
        };
        let aeronefs = [avion(7, 1), avion(8, 0)];
        // Le NH90 (sans fret) n'en est pas ; l'A400M, si.
        assert_eq!(porteurs_fret(&sel(&[7, 8]), &[], &aeronefs, Some(&c)), vec![8]);
        assert_eq!(possible(Ordre::Charger, &sel(&[8]), &[], &aeronefs, Some(&c)), Ok(()));
        assert!(possible(Ordre::Charger, &sel(&[7]), &[], &aeronefs, Some(&c)).is_err());
        assert!(possible(Ordre::Ravitailler, &sel(&[8]), &[], &aeronefs, Some(&c)).is_err());
    }

    #[test]
    fn heliportage_dit_son_etape() {
        use crate::selection::tests::nh90;
        use beta1_common::protocol::{EtapeFret, FretVue, Tournee};
        let etape = |etape, phase, pont| {
            let fret = Some(FretVue { etape, tournee: Tournee::Heliportage });
            travail(&AeronefVue { fret, pont, ..nh90(20, [0.0, 0.0], phase) }).unwrap()
        };
        // En route vers le pont ou posé dessus, c'est un héliportage, pas un simple appontage.
        let route = etape(EtapeFret::VersDepot, PhaseVol::Croisiere, Some(11));
        assert_eq!(route, ("Héliportage", "va se poser sur le pont du navire à vider"));
        let bord = etape(EtapeFret::Chargement, PhaseVol::Pose, Some(11));
        assert_eq!(bord, ("Héliportage", "sur le pont : une formation à pied embarque"));
        // Dans l'autre sens, il charge à terre et sa destination est le pont.
        let fret = Some(FretVue { etape: EtapeFret::VersDestination, tournee: Tournee::Rembarquement });
        let retour = travail(&AeronefVue { fret, pont: Some(11), ..nh90(20, [0.0, 0.0], PhaseVol::Croisiere) });
        assert_eq!(retour, Some(("Rembarquement", "va déposer ses passagers sur le pont du navire")));
        // Sans place où se poser, il dépose au treuil : toujours le même ordre.
        assert_eq!(etape(EtapeFret::Dechargement, PhaseVol::Treuil, None).0, "Héliportage");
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
            vehicule: Some(EtatVehicule {
                carburant: 255,
                passagers: 2,
                perte: 0,
                attelage: Attelage::Libre,
                sans_conducteur: false,
            }),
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
    fn charger_et_destination() {
        let c = catalogue();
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

    /// Une arme qui touche un zombie va le chercher ; ni celle qui ne vise que des feux, ni l'artillerie.
    #[test]
    fn qui_securise_une_commune() {
        let lance = crate::pompiers::tests::lance_incendie();
        let mitrailleuse = TypeArme { id: "mitrailleuse".into(), portee_errants: 30.0, ..lance.clone() };
        let armee_de = |arme: u16| {
            let mut x = contenu();
            x.armes = vec![lance.clone(), mitrailleuse.clone()];
            x.unites[1].armes = vec![beta1_common::catalogue::Dotation {
                arme: beta1_common::catalogue::IdArme(arme),
                coups: [20, 0, 0, 0],
                a_passer: false,
            }];
            let c = Catalogue::new(x).unwrap();
            let unites = [u(0, 1, [0.0, 0.0]), u(1, 0, [2.0, 0.0])];
            [&[0][..], &[1], &[0, 1]].map(|n| possible(Ordre::Securiser, &sel(n), &unites, &[], Some(&c)).is_ok())
        };
        assert_eq!(armee_de(1), [true, false, true]);
        assert_eq!(armee_de(0), [false; 3]);
    }

    /// Le panneau dit combien de tireurs d'une arme servie à deux sont seuls ; ni le pourvoyeur, ni un fusilier n'y compte.
    #[test]
    fn tireurs_sans_second() {
        let servie = beta1_common::catalogue::ArmeServie { portee: 6.0, rechargement_seul: 3.0, precision_seul: 0.7 };
        let mag = TypeArme { id: "mag-58".into(), servie: Some(servie), ..crate::pompiers::tests::lance_incendie() };
        let cartes_de = |a_passer: bool, seconds: [bool; 2]| {
            let mut x = contenu();
            x.armes = vec![mag.clone()];
            let arme = beta1_common::catalogue::IdArme(0);
            x.unites[0].armes = vec![beta1_common::catalogue::Dotation { arme, coups: [20, 0, 0, 0], a_passer }];
            let c = Catalogue::new(x).unwrap();
            let unites = [0, 1].map(|k| UniteVue { secondee: seconds[k as usize], ..u(k, 0, [k as f32, 0.0]) });
            cartes(&sel(&[0, 1]), &unites, &[], (Some(&c), None), &Textes::default())[0].detail()
        };
        assert_eq!(cartes_de(false, [true, false]).as_deref(), Some("1 sans second"));
        assert_eq!(cartes_de(false, [false, false]).as_deref(), Some("2 sans second"));
        assert_eq!(cartes_de(false, [true, true]), None);
        assert_eq!(cartes_de(true, [false, false]), None, "il porte les bandes d'un autre");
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
            vehicule: Some(EtatVehicule {
                carburant: 255,
                passagers: 0,
                perte: 0,
                attelage: Attelage::Libre,
                sans_conducteur: false,
            }),
            ..u(9, 0, [0.0, 0.0])
        }];
        assert!(possible(Ordre::Decontaminer, &sel(&[9]), &vehicule, &[], Some(&c)).is_err());
    }
}
