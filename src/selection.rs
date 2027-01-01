//! Sélection des unités et des aéronefs (logique pure, testée en natif).
//!
//! Clic : l'unité ou l'aéronef le plus proche du curseur, à quelques pixels
//! près ; Maj + clic l'ajoute ou le retire. Maj + glisser : tout ce qui est
//! dans le rectangle. Clic droit : la sélection rejoint le point (en
//! formation, le serveur la place ; un aéronef y va et s'y pose) ; sur un
//! aéronef posé ou un véhicule arrêté qui a des places, les soldats choisis y
//! embarquent ; sur un bâtiment où l'on peut entrer, les soldats choisis y
//! entrent (B-02). T : tenir ; B : les aéronefs et les véhicules choisis
//! débarquent leurs passagers (à l'arrêt).

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::catalogue::{Catalogue, TypeAeronef};

use beta1_common::geo::{Pos, TileId, cap_radians};
use beta1_common::protocol::{
    AeronefVue, Consigne, EtapeFret, MunitionVue, NavireVue, PhaseVol, PositionVue, Sorte, TrainVue, U_EN_MARCHE,
    UniteVue,
};

/// Rayon d'un aéronef dont on ne connaît pas le gabarit (m) : celui du rotor d'un NH90.
pub const RAYON_AERONEF: f32 = 8.0;
/// Rayon d'un véhicule terrestre dont on ne connaît pas le gabarit (m).
pub const RAYON_VEHICULE: f32 = 4.0;
/// Rayon d'un engin étroit (moto, drone), pour qu'on le vise encore (m).
const ETROIT: f32 = 2.0;
/// Une cible à moins d'un pas du clic est dessous (m) : un homme, sans rayon propre, l'est rarement au centimètre.
const DESSOUS: f32 = 0.6;

/// Ce qu'on peut choisir : numéro, position, rayon propre (m) ; un navire ou un véhicule est allongé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cible {
    /// Numéro (celui des ordres).
    pub numero: u32,
    /// Position au sol.
    pub pos: Pos,
    /// Rayon propre, ajouté à celui du clic.
    pub rayon: f32,
    /// Demi-axe (m) : la cible est à `rayon` du segment de `pos - axe` à `pos + axe`, la coque
    /// d'un navire ou la caisse d'un véhicule ; nul pour un disque.
    pub axe: [f32; 2],
    /// Prioritaire quand le clic tombe dessus : un aéronef posé sur le pont d'un navire, plutôt
    /// que le navire.
    pub priorite: bool,
}

impl Cible {
    /// Distance de `p` au bord de la cible (m), négative dedans.
    pub fn distance(&self, p: Pos) -> f32 {
        let v = self.pos.vector_to(p);
        let l2 = self.axe[0] * self.axe[0] + self.axe[1] * self.axe[1];
        let t = if l2 > 0.0 { ((v[0] * self.axe[0] + v[1] * self.axe[1]) / l2).clamp(-1.0, 1.0) } else { 0.0 };
        (v[0] - t * self.axe[0]).hypot(v[1] - t * self.axe[1]) - self.rayon
    }
}

/// Demi-axe (m) d'une cible allongée de cap `cap`, `demi` de son centre à chaque bout.
fn demi_axe(cap: u8, demi: f32) -> [f32; 2] {
    let (s, c) = cap_radians(cap).sin_cos();
    [c * demi, s * demi]
}

/// Longueur et largeur d'un type de véhicule terrestre (m).
fn gabarit(c: Option<&Catalogue>, genre: u16) -> (f32, f32) {
    let vehicule = c.and_then(|c| c.unites().get(usize::from(genre))?.vehicule.as_ref());
    vehicule.map_or((2.0 * RAYON_VEHICULE, 2.0 * RAYON_VEHICULE), |v| (v.longueur, v.largeur))
}

/// Rayon du cercle qui entoure un véhicule terrestre (m) : la moitié de sa longueur.
pub fn rayon_vehicule(c: Option<&Catalogue>, genre: u16) -> f32 {
    (gabarit(c, genre).0 / 2.0).max(ETROIT)
}

/// Le véhicule terrestre `u`, comme cible du clic : sa caisse.
pub fn cible_vehicule(u: &UniteVue, c: Option<&Catalogue>) -> Cible {
    let (longueur, largeur) = gabarit(c, u.genre);
    let rayon = (largeur / 2.0).max(ETROIT);
    let axe = demi_axe(u.cap, (longueur / 2.0 - rayon).max(0.0));
    Cible { numero: u.numero, pos: u.pos, rayon, axe, priorite: false }
}

/// Rayon du cercle qui entoure un aéronef (m) : la moitié de sa longueur ou de son envergure (rotor compris).
pub fn rayon_aeronef(c: Option<&Catalogue>, genre: u16) -> f32 {
    let t = c.and_then(|c| c.aeronefs().get(usize::from(genre)));
    t.map_or(RAYON_AERONEF, |t| (t.longueur.max(t.envergure) / 2.0).max(ETROIT))
}

/// Unités et aéronefs, comme cibles du clic.
pub fn cibles(unites: &[UniteVue], aeronefs: &[AeronefVue], c: Option<&Catalogue>) -> Vec<Cible> {
    let u = unites.iter().map(|u| match u.vehicule {
        Some(_) => cible_vehicule(u, c),
        None => Cible { numero: u.numero, pos: u.pos, rayon: 0.0, axe: [0.0; 2], priorite: false },
    });
    u.chain(aeronefs.iter().map(|a| Cible {
        numero: a.numero,
        pos: a.pos,
        rayon: rayon_aeronef(c, a.genre),
        axe: [0.0; 2],
        priorite: a.pont.is_some() && a.phase == beta1_common::protocol::PhaseVol::Pose,
    }))
    .collect()
}

/// La cible que désigne un clic en `p` : dessous, un avion posé sur un pont avant le navire, puis la plus petite (un
/// homme sous l'aile d'un avion) ; sinon la plus proche, à moins de `rayon` m (plus son rayon propre).
pub fn plus_proche(cibles: &[Cible], p: Pos, rayon: f32) -> Option<u32> {
    let vues: Vec<(&Cible, f32)> = cibles.iter().map(|c| (c, c.distance(p))).filter(|(_, d)| *d <= rayon).collect();
    let par_distance = |a: &&(&Cible, f32), b: &&(&Cible, f32)| a.1.total_cmp(&b.1).then(a.0.numero.cmp(&b.0.numero));
    let dessous = vues.iter().filter(|(_, d)| *d <= DESSOUS).min_by(|a, b| {
        let rang = |c: &Cible| !c.priorite;
        rang(a.0).cmp(&rang(b.0)).then(a.0.rayon.total_cmp(&b.0.rayon)).then(par_distance(a, b))
    });
    dessous.or_else(|| vues.iter().min_by(par_distance)).map(|(c, _)| c.numero)
}

/// Le véhicule prend des passagers. Sans catalogue, on suppose des places : le serveur refusera
/// au besoin.
pub fn a_des_places(c: Option<&Catalogue>, u: &UniteVue) -> bool {
    c.and_then(|c| c.unites().get(usize::from(u.genre)))
        .is_none_or(|t| t.vehicule.as_ref().is_some_and(|v| v.places > 0))
}

/// Ce type de navire a un pont d'envol.
pub fn pont(c: Option<&Catalogue>, genre: u16) -> bool {
    c.and_then(|c| c.navires().get(usize::from(genre))).is_some_and(|t| t.pont.is_some())
}

/// Navires, comme cibles du clic (à leur position dessinée, `position`) : leur coque, pour
/// choisir un engin de débarquement rangé contre celle d'un autre.
pub fn cibles_navires(
    navires: &[NavireVue],
    c: Option<&Catalogue>,
    position: impl Fn(u32) -> Option<Pos>,
) -> Vec<Cible> {
    navires
        .iter()
        .map(|n| {
            let t = c.and_then(|c| c.navires().get(usize::from(n.genre)));
            let (longueur, largeur) = t.map_or((20.0, 20.0), |t| (t.longueur, t.largeur));
            let axe = demi_axe(n.cap, (longueur - largeur).max(0.0) / 2.0);
            let pos = position(n.numero).unwrap_or(n.pos);
            Cible { numero: n.numero, pos, rayon: largeur / 2.0, axe, priorite: false }
        })
        .collect()
}

/// Hauteurs, de la flottaison au pont, où l'on cherche si le rayon de l'œil touche la coque.
const PALIERS: u8 = 8;

/// Navire à pont d'envol sous le point `p` (`rayon` : celui du clic), s'il y en a un : sa coque, si on le voit, ou l'icône
/// d'un navire `loin`, connu par sa seule position. Le pont est plus haut que la mer que l'on vise à travers lui : on suit
/// le rayon de l'œil (sa position au sol et son altitude, m) de la flottaison au pont ; sans lui, la coque est élargie
/// d'autant.
pub fn pont_sous(
    p: Pos,
    (navires, loin): (&[NavireVue], &[PositionVue]),
    c: Option<&Catalogue>,
    rayon: f32,
    oeil: Option<(Pos, f32)>,
    position: impl Fn(u32) -> Option<Pos>,
) -> Option<u32> {
    let hauteur = |genre: u16| Some(c?.navires().get(usize::from(genre))?.pont.as_ref()?.hauteur);
    let vus: Vec<NavireVue> = navires.iter().filter(|n| hauteur(n.genre).is_some()).copied().collect();
    let coques = cibles_navires(&vus, c, position).into_iter().zip(vus.iter().map(|n| n.genre));
    let au_loin = loin.iter().filter(|x| x.sorte == Sorte::Navire && navires.iter().all(|n| n.numero != x.numero));
    // Une icône est plus large que le curseur : on la vise d'aussi loin qu'elle se voit.
    let icones = au_loin.map(|x| {
        let large = rayon_navire(c, x.genre) + rayon;
        (Cible { numero: x.numero, pos: x.pos(), rayon: large, axe: [0.0; 2], priorite: false }, x.genre)
    });
    let distance = |x: &Cible, h: f32| match oeil {
        Some((oeil, z)) => {
            let v = p.vector_to(oeil);
            let a_la_hauteur = |k: u8| {
                let t = (h * f32::from(k) / f32::from(PALIERS) / z.max(1.0)).min(1.0);
                x.distance(p.offset([v[0] * t, v[1] * t]))
            };
            (0..=PALIERS).map(a_la_hauteur).fold(f32::INFINITY, f32::min)
        }
        None => x.distance(p) - h,
    };
    coques
        .chain(icones)
        .filter_map(|(x, genre)| Some((distance(&x, hauteur(genre)?), x.numero)))
        .filter(|(d, _)| *d <= rayon)
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|x| x.1)
}

/// Rayon d'un navire pour le dessin de la sélection et la navette (m) : la moitié de sa longueur, 10 m au moins.
pub fn rayon_navire(c: Option<&Catalogue>, genre: u16) -> f32 {
    c.and_then(|c| c.navires().get(usize::from(genre))).map_or(10.0, |t| (t.longueur / 2.0).max(10.0))
}

/// Ce que fait un navire : l'étape de sa navette ou de son convoi de colons, ou échoué, en route, à flot.
pub fn marche_navire(n: &NavireVue) -> &'static str {
    use beta1_common::protocol::{EtapeNavette, SensNavette};
    if let Some(e) = n.convoi {
        return crate::colons::etape(e);
    }
    if let Some(x) = n.navette.filter(|x| x.sens == SensNavette::Reprend) {
        return match x.etape {
            EtapeNavette::VersPlage => "reprise de stocks : va à la grève",
            EtapeNavette::ATerre if n.echoue => "reprise de stocks : charge",
            EtapeNavette::ATerre => "reprise de stocks : s'échoue",
            EtapeNavette::VersNavire => "reprise de stocks : va au navire",
            EtapeNavette::AuNavire => "reprise de stocks : au navire",
        };
    }
    match n.navette.map(|x| (x.etape, x.sens.retour())) {
        Some((EtapeNavette::VersNavire, false)) => "navette : va au navire",
        Some((EtapeNavette::AuNavire, false)) => "navette : charge",
        Some((EtapeNavette::VersPlage, false)) => "navette : va à la grève",
        Some((EtapeNavette::ATerre, false)) if n.echoue => "navette : débarque",
        Some((EtapeNavette::ATerre, false)) => "navette : s'échoue",
        Some((EtapeNavette::VersPlage, true)) => "rembarquement : va à la grève",
        Some((EtapeNavette::ATerre, true)) if n.echoue => "rembarquement : embarque",
        Some((EtapeNavette::ATerre, true)) => "rembarquement : s'échoue",
        Some((EtapeNavette::VersNavire, true)) => "rembarquement : va au navire",
        Some((EtapeNavette::AuNavire, true)) => "rembarquement : au navire",
        None if n.echoue => "échoué",
        None if n.but.is_some() || n.patrouille.is_some() => "en route",
        None => "à flot",
    }
}

/// Rayon d'une munition en vol pour le clic (m) : large, elle file vite.
pub const RAYON_MUNITION: f32 = 25.0;

/// Munitions en vol, comme cibles du clic (à leur position dessinée, `position`).
pub fn cibles_munitions(munitions: &[MunitionVue], position: impl Fn(u32) -> Option<Pos>) -> Vec<Cible> {
    munitions
        .iter()
        .map(|m| Cible {
            numero: m.numero,
            pos: position(m.numero).unwrap_or(m.pos),
            rayon: RAYON_MUNITION,
            axe: [0.0; 2],
            priorite: false,
        })
        .collect()
}

/// État d'un aéronef en mots.
pub fn phase(p: PhaseVol) -> &'static str {
    match p {
        PhaseVol::Pose => "posé",
        PhaseVol::Montee => "décolle",
        PhaseVol::Croisiere => "en vol",
        PhaseVol::Descente => "se pose",
        PhaseVol::Panne => "panne sèche",
        PhaseVol::Roulage => "roule sur la piste",
        PhaseVol::Taxi => "roule au sol",
        PhaseVol::Treuil => "au treuil",
    }
}

/// On y monte à pied : posé, ou au treuil, sauf avec une charge suspendue à déposer ; des places, et une soute qui les
/// laisse ([`transporte`]). Sans catalogue, on suppose des places.
pub fn on_y_monte(c: Option<&Catalogue>, a: &AeronefVue) -> bool {
    let arrete = a.phase == PhaseVol::Pose || a.phase == PhaseVol::Treuil && a.charge.is_none();
    let t = c.and_then(|c| c.aeronefs().get(usize::from(a.genre)));
    arrete && t.is_none_or(|t| t.places > 0 && transporte(t, a))
}

/// Il prend des passagers et du fret : toujours, sauf un bombardier d'eau, soute vide seulement
/// ([`TypeAeronef::transporte`]), et vidée de ce qu'elle avait quand on l'a voulue ainsi.
pub fn transporte(t: &TypeAeronef, a: &AeronefVue) -> bool {
    t.transporte(a.chargement) && (a.emport == 0 || t.emport(a.chargement).is_some())
}

/// Il peut se tenir au treuil au-dessus d'un bâtiment (D-03) : pas avec une charge suspendue.
fn treuille(a: &AeronefVue, c: Option<&Catalogue>) -> bool {
    let t = c.and_then(|c| c.aeronefs().get(usize::from(a.genre)));
    a.charge.is_none() && t.is_some_and(|t| t.treuil.is_some())
}

/// État d'un aéronef en mots, avec sa piste : un avion posé sans emplacement la bloque, un
/// avion posé sur son emplacement qui a un ordre de vol (se poser ailleurs, patrouiller,
/// frapper) attend qu'elle se libère (`avion` : voilure fixe).
pub fn etat_aeronef(a: &AeronefVue, avion: bool) -> &'static str {
    let ordre_de_vol = a.but.is_some() || a.patrouille.is_some() || a.frappe.is_some();
    let pose = a.phase == PhaseVol::Pose;
    if a.pont.is_some() {
        return if pose { "posé sur le pont" } else { "va se poser sur le pont" };
    }
    match (a.phase, a.charge) {
        (PhaseVol::Croisiere, Some(_)) => return "en vol, un véhicule sous élingue",
        (PhaseVol::Treuil, Some(_)) => return "dépose sa charge",
        _ => {}
    }
    match a.fret.map(|f| f.etape).filter(|_| pose) {
        Some(EtapeFret::Chargement) => return "charge",
        Some(EtapeFret::Dechargement) => return "décharge",
        _ => {}
    }
    if crate::pistes::bloque(a, avion) {
        "bloque la piste"
    } else if avion && a.phase == PhaseVol::Pose && a.emplacement.is_some() && ordre_de_vol {
        "attend la piste"
    } else {
        phase(a.phase)
    }
}

/// Avion (voilure fixe) d'après le catalogue.
pub fn avion(c: Option<&Catalogue>, genre: u16) -> bool {
    c.and_then(|c| c.aeronefs().get(usize::from(genre))).is_some_and(|t| t.voilure_fixe.is_some())
}

/// Unités sélectionnées, par numéro.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection(pub BTreeSet<u32>);

impl Selection {
    /// Clic en `p` : la cible la plus proche à moins de `rayon` m (plus son rayon propre).
    /// Sans `ajouter`, elle remplace la sélection (un clic dans le vide la vide) ; avec, elle
    /// y entre ou en sort.
    pub fn cliquer(&mut self, cibles: &[Cible], p: Pos, rayon: f32, ajouter: bool) {
        let proche = plus_proche(cibles, p, rayon);
        if !ajouter {
            self.0.clear();
        }
        if let Some(n) = proche {
            if ajouter && self.0.contains(&n) {
                self.0.remove(&n);
            } else {
                self.0.insert(n);
            }
        }
    }

    /// Choisit les unités d'une icône de la carte ou du globe : sans `ajouter`, elles
    /// remplacent la sélection ; avec, elles y entrent, ou en sortent si elles y étaient toutes.
    pub fn choisir(&mut self, numeros: &[u32], ajouter: bool) {
        if !ajouter {
            self.0.clear();
        }
        if ajouter && numeros.iter().all(|n| self.0.contains(n)) {
            for n in numeros {
                self.0.remove(n);
            }
        } else {
            self.0.extend(numeros.iter().copied());
        }
    }

    /// Toutes les cibles dont le point à l'écran (`points` : numéro, pixels) tombe dans le
    /// rectangle de coins `a` et `b` (pixels), ajoutées à la sélection si `ajouter`. Le
    /// rectangle est celui de l'écran, pas du sol : en vue inclinée, il ne se déforme pas.
    pub fn rectangle(
        &mut self,
        points: impl IntoIterator<Item = (u32, [f32; 2])>,
        a: [f32; 2],
        b: [f32; 2],
        ajouter: bool,
    ) {
        if !ajouter {
            self.0.clear();
        }
        let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
        let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
        for (n, p) in points {
            if (x0..=x1).contains(&p[0]) && (y0..=y1).contains(&p[1]) {
                self.0.insert(n);
            }
        }
    }

    /// Numéros, croissants.
    pub fn numeros(&self) -> Vec<u32> {
        self.0.iter().copied().collect()
    }

    /// Ordres d'un clic droit en `p` (`rayon` : celui du clic) : sur un aéronef posé ou au treuil, ou un
    /// véhicule arrêté qui a des places, les soldats choisis y embarquent, les véhicules
    /// choisis restent ; sur un chantier (`chantier` : son centre), ceux qui savent bâtir
    /// vont bâtir sa zone, les autres y vont ; sur un bâtiment où l'on peut entrer
    /// (`batiment` : sa tile et son identifiant), les soldats choisis y entrent et les
    /// véhicules y vont ; sur un incinérateur ou une fosse commune (`site` : son numéro), les
    /// personnes sanitaires et les véhicules qui ont un plateau s'y affectent (A-16), les autres
    /// y vont ; ailleurs, soldats et véhicules y vont (une formation). Les aéronefs choisis y
    /// vont et s'y posent ; sur un bâtiment où l'on peut entrer, ceux qui ont un treuil se tiennent au-dessus.
    #[allow(clippy::too_many_arguments)]
    pub fn clic_droit(
        &self,
        unites: &[UniteVue],
        aeronefs: &[AeronefVue],
        c: Option<&Catalogue>,
        p: Pos,
        rayon: f32,
        chantier: Option<Pos>,
        batiment: Option<(TileId, u64)>,
        site: Option<u32>,
    ) -> Vec<(Vec<u32>, Consigne)> {
        let choisies = || unites.iter().filter(|u| self.0.contains(&u.numero));
        let soldats: Vec<u32> = choisies().filter(|u| u.vehicule.is_none()).map(|u| u.numero).collect();
        let vehicules: Vec<u32> = choisies().filter(|u| u.vehicule.is_some()).map(|u| u.numero).collect();
        let choisis = aeronefs.iter().filter(|a| self.0.contains(&a.numero));
        let (treuils, appareils): (Vec<&AeronefVue>, Vec<&AeronefVue>) =
            choisis.partition(|a| batiment.is_some() && chantier.is_none() && treuille(a, c));
        let numeros = |v: Vec<&AeronefVue>| -> Vec<u32> { v.into_iter().map(|a| a.numero).collect() };
        let poses = aeronefs.iter().filter(|a| on_y_monte(c, a));
        let arretes = unites
            .iter()
            .filter(|u| u.vehicule.is_some() && u.drapeaux & U_EN_MARCHE == 0 && a_des_places(c, u))
            .map(|u| (cible_vehicule(u, c).distance(p), u.numero));
        let vise = poses
            .map(|a| (a.pos.distance(p) - rayon_aeronef(c, a.genre), a.numero))
            .chain(arretes)
            .filter(|(d, _)| *d <= rayon)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, n)| n);
        let mut ordres = Vec::new();
        match vise {
            Some(vehicule) => {
                if !soldats.is_empty() {
                    ordres.push((soldats, Consigne::Embarquer { vehicule }));
                }
            }
            None => {
                let (mut au_sol, mut vehicules) = (soldats, vehicules);
                if let (Some(site), Some(c)) = (site, c) {
                    let type_de = |n: &u32| {
                        unites.iter().find(|u| u.numero == *n).and_then(|u| c.unites().get(usize::from(u.genre)))
                    };
                    let (mut affectes, autres): (Vec<u32>, Vec<u32>) =
                        au_sol.iter().partition(|n| type_de(n).is_some_and(|t| t.sanitaire));
                    let (camions, autres_vehicules): (Vec<u32>, Vec<u32>) = vehicules.iter().partition(|n| {
                        type_de(n)
                            .and_then(|t| t.vehicule.as_ref())
                            .and_then(|v| v.fret)
                            .is_some_and(|f| f.volume > 0.0)
                    });
                    affectes.extend(camions);
                    affectes.sort_unstable();
                    if !affectes.is_empty() {
                        ordres.push((affectes, Consigne::TraiterCorps { site }));
                    }
                    (au_sol, vehicules) = (autres, autres_vehicules);
                }
                if let Some((tile, batiment)) = batiment.filter(|_| chantier.is_none() && !au_sol.is_empty()) {
                    ordres.push((std::mem::take(&mut au_sol), Consigne::Entrer { tile, batiment }));
                }
                // Sur un chantier, les véhicules à fret approvisionnent ceux de la zone (D-03).
                if let (Some(zone), Some(c)) = (chantier, c) {
                    let fret = |n: &u32| {
                        unites.iter().find(|u| u.numero == *n).is_some_and(|u| {
                            c.unites()
                                .get(usize::from(u.genre))
                                .is_some_and(|t| t.vehicule.as_ref().is_some_and(|v| v.fret.is_some()))
                        })
                    };
                    let (camions, autres): (Vec<u32>, Vec<u32>) = vehicules.iter().partition(|n| fret(n));
                    if !camions.is_empty() {
                        ordres.push((camions, Consigne::Approvisionner { zone }));
                    }
                    vehicules = autres;
                }
                if let (Some(zone), Some(c)) = (chantier, c) {
                    let batit = |n: &u32| {
                        unites.iter().find(|u| u.numero == *n).is_some_and(|u| {
                            c.constructions().iter().any(|t| t.batisseurs.iter().any(|b| b.0 == u.genre))
                        })
                    };
                    // Les engins du génie avec les sapeurs.
                    let mut batisseurs: Vec<u32> = au_sol.extract_if(.., |n| batit(n)).collect();
                    batisseurs.extend(vehicules.extract_if(.., |n| batit(n)));
                    batisseurs.sort_unstable();
                    if !batisseurs.is_empty() {
                        ordres.push((batisseurs, Consigne::Batir { zone }));
                    }
                }
                au_sol.extend(vehicules);
                au_sol.sort_unstable();
                if !au_sol.is_empty() {
                    ordres.push((au_sol, Consigne::Rejoindre { but: p }));
                }
            }
        }
        if let Some((tile, batiment)) = batiment.filter(|_| !treuils.is_empty()) {
            ordres.push((numeros(treuils), Consigne::Entrer { tile, batiment }));
        }
        if !appareils.is_empty() {
            ordres.push((numeros(appareils), Consigne::Rejoindre { but: p }));
        }
        ordres
    }

    /// Aéronefs et véhicules choisis : ceux à qui B fait débarquer les passagers.
    pub fn contenants(&self, unites: &[UniteVue], aeronefs: &[AeronefVue]) -> Vec<u32> {
        let v = unites.iter().filter(|u| u.vehicule.is_some()).map(|u| u.numero);
        let mut n: Vec<u32> = v.chain(aeronefs.iter().map(|a| a.numero)).filter(|n| self.0.contains(n)).collect();
        n.sort_unstable();
        n
    }
}

/// Numéros choisis qui ne sont ni des unités, ni des aéronefs, ni des navires proches (`proches`), mais que le
/// serveur connaît (`de_loin`, [`crate::state::ClientState::de_loin`]) : choisis de loin, sur la carte ou le
/// globe, ou en haute mer. Croissants.
pub fn lointaines(sel: &Selection, proches: impl IntoIterator<Item = u32>, de_loin: &BTreeSet<u32>) -> Vec<u32> {
    let proches: BTreeSet<u32> = proches.into_iter().collect();
    sel.0.iter().copied().filter(|n| !proches.contains(n) && de_loin.contains(n)).collect()
}

/// Ce que montre le dernier état du serveur.
#[derive(Debug, Clone, Default)]
pub struct Recu<'a> {
    pub unites: &'a [UniteVue],
    pub aeronefs: &'a [AeronefVue],
    pub munitions: &'a [MunitionVue],
    pub navires: &'a [NavireVue],
    pub trains: &'a [TrainVue],
    /// Connus de loin ([`crate::state::ClientState::de_loin`]).
    pub de_loin: BTreeSet<u32>,
    /// Choisies encore à bord d'un navire, connues par l'organigramme seul (G-06).
    pub embarquees: BTreeSet<u32>,
    /// Navires en haute mer (G-01) : ils ne sont plus où on les a vus.
    pub au_large: BTreeSet<u32>,
}

/// Dernier état connu de ce qui est choisi : la sélection survit au
/// dézoom (le serveur n'envoie que ce qui est à moins de [`RAYON_UNITES`] de la vue).
/// Une unité choisie absente alors qu'elle devrait se voir (perdue, à bord) est oubliée.
///
/// [`RAYON_UNITES`]: beta1_common::protocol::RAYON_UNITES
#[derive(Debug, Clone, Default)]
pub struct Connues {
    unites: BTreeMap<u32, UniteVue>,
    aeronefs: BTreeMap<u32, AeronefVue>,
    navires: BTreeMap<u32, NavireVue>,
    trains: BTreeMap<u32, TrainVue>,
}

/// En deçà de cette distance de la vue (m), une unité absente n'existe plus pour nous.
const VUE_SURE: f32 = beta1_common::protocol::RAYON_UNITES * 0.9;

impl Connues {
    /// Après un état reçu, vu de `vue` : retient les choisies vues, oublie les disparues, et retire de la
    /// sélection ce qui n'existe plus. Une munition choisie le reste tant qu'elle est vue, et la quitte à
    /// l'impact.
    pub fn retenir(&mut self, sel: &mut Selection, recu: &Recu, vue: Pos) {
        let &Recu { unites, aeronefs, munitions, navires, trains, .. } = recu;
        for n in navires.iter().filter(|n| sel.0.contains(&n.numero)) {
            self.navires.insert(n.numero, *n);
        }
        let vue_n: BTreeSet<u32> = navires.iter().map(|n| n.numero).collect();
        let ailleurs = |k: &u32, n: &NavireVue| n.pos.distance(vue) > VUE_SURE && !recu.au_large.contains(k);
        self.navires.retain(|k, n| sel.0.contains(k) && (vue_n.contains(k) || ailleurs(k, n)));
        for u in unites.iter().filter(|u| sel.0.contains(&u.numero)) {
            self.unites.insert(u.numero, *u);
        }
        for a in aeronefs.iter().filter(|a| sel.0.contains(&a.numero)) {
            self.aeronefs.insert(a.numero, *a);
        }
        let vue_u: BTreeSet<u32> = unites.iter().map(|u| u.numero).collect();
        let vue_a: BTreeSet<u32> = aeronefs.iter().map(|a| a.numero).collect();
        // Hors de vue, la liste du monde entier dit qui vit encore ; pas encore reçue, on ne sait pas.
        let vit = |n: &u32| recu.de_loin.is_empty() || recu.de_loin.contains(n);
        self.unites.retain(|n, u| sel.0.contains(n) && (vue_u.contains(n) || u.pos.distance(vue) > VUE_SURE && vit(n)));
        self.aeronefs
            .retain(|n, a| sel.0.contains(n) && (vue_a.contains(n) || a.pos.distance(vue) > VUE_SURE && vit(n)));
        self.trains.retain(|n, t| {
            sel.0.contains(n) && (trains.iter().any(|x| x.numero == *n) || t.pos().distance(vue) > VUE_SURE)
        });
        self.trains.extend(trains.iter().filter(|t| sel.0.contains(&t.numero)).map(|t| (t.numero, t.clone())));
        let en_vol: BTreeSet<u32> = munitions.iter().map(|m| m.numero).collect();
        // Hors de vue, une unité choisie sur la carte ou le globe reste choisie tant que le serveur la connaît.
        sel.0.retain(|n| {
            self.unites.contains_key(n)
                || self.aeronefs.contains_key(n)
                || self.navires.contains_key(n)
                || self.trains.contains_key(n)
                || en_vol.contains(n)
                || recu.de_loin.contains(n)
                || recu.embarquees.contains(n)
        });
    }

    /// Unités vues, plus les choisies hors de vue (dernier état connu).
    pub fn unites(&self, vues: &[UniteVue]) -> Vec<UniteVue> {
        let mut v = vues.to_vec();
        let deja: BTreeSet<u32> = vues.iter().map(|u| u.numero).collect();
        v.extend(self.unites.values().filter(|u| !deja.contains(&u.numero)).copied());
        v.sort_by_key(|u| u.numero);
        v
    }

    /// Navires vus, plus les choisis hors de vue.
    pub fn navires(&self, vues: &[NavireVue]) -> Vec<NavireVue> {
        let mut v = vues.to_vec();
        let deja: BTreeSet<u32> = vues.iter().map(|n| n.numero).collect();
        v.extend(self.navires.values().filter(|n| !deja.contains(&n.numero)).copied());
        v.sort_by_key(|n| n.numero);
        v
    }

    /// Trains choisis : ceux qu'on voit (`vus`), puis les autres, à leur dernier état connu ; numéros croissants.
    pub fn trains(&self, vus: &[TrainVue]) -> Vec<TrainVue> {
        let a_jour = |t: &TrainVue| vus.iter().find(|x| x.numero == t.numero).unwrap_or(t).clone();
        self.trains.values().map(a_jour).collect()
    }

    /// Aéronefs vus, plus les choisis hors de vue.
    pub fn aeronefs(&self, vues: &[AeronefVue]) -> Vec<AeronefVue> {
        let mut v = vues.to_vec();
        let deja: BTreeSet<u32> = vues.iter().map(|a| a.numero).collect();
        v.extend(self.aeronefs.values().filter(|a| !deja.contains(&a.numero)).copied());
        v.sort_by_key(|a| a.numero);
        v
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::catalogue::{
        ClasseItineraire, Contenu, IdItineraire, Motorisation, Textes as Source, TypeAeronef, TypeUnite,
    };
    use beta1_common::geo::TileId;
    use beta1_common::protocol::{Attelage, EtatVehicule};

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };

    fn u(numero: u32, genre: u16, d: [f32; 2]) -> UniteVue {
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

    /// Un véhicule en état, vide.
    pub(crate) const EN_ETAT: EtatVehicule =
        EtatVehicule { carburant: 255, passagers: 0, perte: 0, attelage: Attelage::Libre, sans_conducteur: false };

    fn catalogue() -> Catalogue {
        let unite = |id: &str| TypeUnite {
            id: id.into(),
            itineraire: IdItineraire(0),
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
        let vehicule = |id: &str, places| TypeUnite {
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
            ..unite(id)
        };
        Catalogue::new(Contenu {
            ressources: vec![beta1_common::catalogue::TypeRessource {
                id: "f-34".into(),
                unite: beta1_common::catalogue::UniteCompte::Litre,
                masse: 0.8,
                volume: 1.0,
                feu: 0.0,
            }],
            mods: vec![("base".into(), "0.1.0".into())],
            itineraires: vec![ClasseItineraire {
                id: "pieton".into(),
                masse_t: 0,
                largeur_dm: 0,
                hauteur_dm: 0,
                chenille: true,
                vmax: [8; 7],
                pluie: 1.0,
                neige: 1.0,
            }],
            unites: vec![unite("chef-de-groupe"), unite("fusilier"), vehicule("leclerc", 0), vehicule("vbci", 9)],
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
                treuil: Some(beta1_common::catalogue::Treuil { hauteur: 30.0, montee: 30.0, descente: 5.0 }),
                elingue: None,
                heliportage: Some(beta1_common::catalogue::Heliportage { chargement: 90.0 }),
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
                source: "# Textes\n\nunite-chef-de-groupe = Chef de groupe\nunite-fusilier = Fusilier\naeronef-nh90-caiman-tth = NH90 Caïman\nunite-vbci = VBCI\nunite-leclerc = Leclerc\n"
                    .into(),
            }],
            ..Default::default()
        })
        .unwrap()
    }

    /// Un équipier sanitaire, un fusilier, un camion à plateau (GBC 180) et un VBCI sans plateau.
    fn catalogue_sanitaire() -> Catalogue {
        let base = catalogue();
        let types = base.unites();
        let (fusilier, vbci) = (types[1].clone(), types[3].clone());
        let sanitaire = TypeUnite { id: "equipier-sanitaire".into(), sanitaire: true, ..fusilier.clone() };
        let mut gbc = TypeUnite { id: "gbc-180".into(), ..vbci.clone() };
        if let Some(v) = gbc.vehicule.as_mut() {
            v.fret = Some(beta1_common::catalogue::Fret {
                masse: 4000.0,
                volume: 20_000.0,
                citerne: 0.0,
                debit: 500.0,
                levage: 0.0,
            });
        }
        Catalogue::new(Contenu {
            ressources: base.ressources().to_vec(),
            mods: vec![("base".into(), "0.1.0".into())],
            itineraires: base.itineraires().to_vec(),
            unites: vec![sanitaire, fusilier, gbc, vbci],
            ..Default::default()
        })
        .unwrap()
    }

    /// Sur un chantier, un engin du génie bâtit avec ceux à pied, et le camion l'approvisionne.
    #[test]
    fn clic_droit_sur_un_chantier() {
        use beta1_common::catalogue::{IdUnite, Terrassement, TypeConstruction};
        let etat = Some(EN_ETAT);
        let base = catalogue_sanitaire();
        let mur = crate::constructions::tests::catalogue().constructions()[2].clone();
        let talus = TypeConstruction {
            batisseurs: vec![IdUnite(0), IdUnite(3)],
            terrassement: Some(Terrassement { creuse: false, flanc: 0.2 }),
            ..mur
        };
        let c = Catalogue::new(Contenu { constructions: vec![talus], ..base.contenu().clone() }).unwrap();
        let unites = [
            u(0, 0, [0.0, 0.0]),
            UniteVue { vehicule: etat, ..u(1, 2, [30.0, 0.0]) },
            UniteVue { vehicule: etat, ..u(2, 3, [60.0, 0.0]) },
        ];
        let mut s = Selection::default();
        s.rectangle(ecran(&cibles(&unites, &[], None)), [-1.0, -1.0], [61.0, 1.0], false);
        let p = BREST.offset([200.0, 0.0]);
        assert_eq!(
            s.clic_droit(&unites, &[], Some(&c), p, 1.0, Some(p), None, None),
            [(vec![1], Consigne::Approvisionner { zone: p }), (vec![0, 2], Consigne::Batir { zone: p })]
        );
    }

    #[test]
    fn clic_droit_sur_un_site_de_traitement() {
        let etat = Some(EN_ETAT);
        let unites = [
            u(0, 0, [0.0, 0.0]),
            u(1, 0, [2.0, 0.0]),
            u(2, 1, [4.0, 0.0]),
            UniteVue { vehicule: etat, ..u(3, 2, [30.0, 0.0]) },
            UniteVue { vehicule: etat, ..u(4, 3, [60.0, 0.0]) },
        ];
        let c = catalogue_sanitaire();
        let mut s = Selection::default();
        s.rectangle(ecran(&cibles(&unites, &[], None)), [-1.0, -1.0], [61.0, 1.0], false);
        let p = BREST.offset([200.0, 0.0]);
        // Les sanitaires et le camion à plateau s'y affectent ; le fusilier et le VBCI y vont.
        assert_eq!(
            s.clic_droit(&unites, &[], Some(&c), p, 1.0, None, None, Some(77)),
            [(vec![0, 1, 3], Consigne::TraiterCorps { site: 77 }), (vec![2, 4], Consigne::Rejoindre { but: p })]
        );
        // Ailleurs, tous y vont.
        assert_eq!(
            s.clic_droit(&unites, &[], Some(&c), p, 1.0, None, None, None),
            [(vec![0, 1, 2, 3, 4], Consigne::Rejoindre { but: p })]
        );
    }

    pub(crate) fn nh90(numero: u32, d: [f32; 2], phase: PhaseVol) -> AeronefVue {
        AeronefVue {
            numero,
            genre: 0,
            pos: BREST.offset(d),
            hauteur: 0,
            cap: 0,
            phase,
            carburant: 189,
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
        }
    }

    /// Projection d'essai : un pixel par mètre depuis Brest.
    fn ecran(c: &[Cible]) -> Vec<(u32, [f32; 2])> {
        c.iter().map(|c| (c.numero, BREST.vector_to(c.pos))).collect()
    }

    #[test]
    fn choisir_une_icone_et_unites_lointaines() {
        let mut s = Selection::default();
        s.choisir(&[3, 4], false);
        assert_eq!(s.numeros(), vec![3, 4]);
        s.choisir(&[7], true);
        assert_eq!(s.numeros(), vec![3, 4, 7]);
        // Maj sur une icône déjà toute choisie : elle sort de la sélection.
        s.choisir(&[3, 4], true);
        assert_eq!(s.numeros(), vec![7]);
        s.choisir(&[1], false);
        assert_eq!(s.numeros(), vec![1]);
        // Choisies de loin : connues par leur position, pas proches.
        let s = Selection([1, 2, 5, 9].into_iter().collect());
        assert_eq!(lointaines(&s, [2], &[1, 2, 9].into()), vec![1, 9]);
    }

    #[test]
    fn clic_et_rectangle() {
        let unites = [u(0, 0, [0.0, 0.0]), u(1, 1, [2.0, 0.0]), u(2, 1, [4.0, 0.0]), u(3, 1, [50.0, 0.0])];
        let unites = cibles(&unites, &[], None);
        let mut s = Selection::default();
        s.cliquer(&unites, BREST.offset([1.8, 0.3]), 1.5, false);
        assert_eq!(s.numeros(), [1]);
        s.cliquer(&unites, BREST.offset([0.1, 0.0]), 1.5, true);
        assert_eq!(s.numeros(), [0, 1]);
        s.cliquer(&unites, BREST.offset([0.1, 0.0]), 1.5, true);
        assert_eq!(s.numeros(), [1], "Maj + clic retire");
        s.cliquer(&unites, BREST.offset([20.0, 0.0]), 1.5, false);
        assert!(s.numeros().is_empty(), "clic dans le vide");
        s.rectangle(ecran(&unites), [5.0, 1.0], [-1.0, -1.0], false);
        assert_eq!(s.numeros(), [0, 1, 2]);
    }

    #[test]
    fn un_vehicule_se_choisit_sur_toute_sa_caisse() {
        let camion = |numero, cap, pos| UniteVue { vehicule: Some(EN_ETAT), cap, ..u(numero, 2, pos) };
        let mut x = catalogue().contenu().clone();
        let v = x.unites[2].vehicule.as_mut().unwrap();
        (v.longueur, v.largeur) = (16.0, 2.5);
        let c = Catalogue::new(x).unwrap();
        // Un semi-remorque vers l'est, un autre 5 m au nord de lui.
        let unites = [camion(1, 0, [0.0, 0.0]), camion(2, 0, [0.0, 5.0])];
        let choisi = |c: Option<&Catalogue>, d| plus_proche(&cibles(&unites, &[], c), BREST.offset(d), 1.0);
        assert_eq!(choisi(Some(&c), [7.5, 0.5]), Some(1));
        assert_eq!(choisi(Some(&c), [-7.5, 4.5]), Some(2));
        assert_eq!(choisi(Some(&c), [10.0, 0.0]), None);
        assert_eq!(choisi(Some(&c), [0.0, -3.5]), None, "à côté de la caisse");
        // Sans catalogue : un disque.
        assert_eq!(choisi(None, [7.5, 0.5]), None);
        assert_eq!((rayon_vehicule(Some(&c), 2), rayon_vehicule(None, 2)), (8.0, RAYON_VEHICULE));
        // Un clic droit au bout de la remorque y fait monter.
        let mut x = c.contenu().clone();
        x.unites[2].vehicule.as_mut().unwrap().places = 4;
        let c = Catalogue::new(x).unwrap();
        let tous = [u(0, 0, [30.0, 0.0]), unites[0]];
        let o =
            Selection([0].into()).clic_droit(&tous, &[], Some(&c), BREST.offset([-7.5, 0.0]), 1.0, None, None, None);
        assert_eq!(o, [(vec![0], Consigne::Embarquer { vehicule: 1 })]);
    }

    #[test]
    fn un_homme_sous_l_aile_se_choisit_avant_l_avion() {
        let mut x = catalogue().contenu().clone();
        (x.aeronefs[0].longueur, x.aeronefs[0].envergure) = (45.1, 42.4);
        let c = Catalogue::new(x).unwrap();
        let (unites, aeronefs) = ([u(1, 0, [15.0, 0.0])], [nh90(8, [0.0, 0.0], PhaseVol::Pose)]);
        let choisi = |d| plus_proche(&cibles(&unites, &aeronefs, Some(&c)), BREST.offset(d), 3.0);
        assert_eq!(choisi([20.0, 0.0]), Some(8), "sous le bout de l'aile");
        assert_eq!(choisi([15.3, 0.2]), Some(1), "sur l'homme");
        assert_eq!(choisi([13.0, 0.0]), Some(8), "à deux mètres de lui, sous l'aile");
        assert_eq!(choisi([30.0, 0.0]), None);
    }

    #[test]
    fn aeronef_choisi_embarquer() {
        let unites = [u(0, 0, [0.0, 0.0]), u(1, 1, [2.0, 0.0]), u(2, 1, [4.0, 0.0])];
        let aeronefs = [nh90(8, [40.0, 0.0], PhaseVol::Pose), nh90(9, [200.0, 0.0], PhaseVol::Croisiere)];
        let c = catalogue();
        let mut s = Selection::default();
        // Le rotor compte : un clic à 6 m du centre choisit l'aéronef.
        s.cliquer(&cibles(&unites, &aeronefs, None), BREST.offset([46.0, 0.0]), 1.5, false);
        assert_eq!(s.numeros(), [8]);
        assert_eq!(s.contenants(&unites, &aeronefs), [8]);
        // Soldats choisis, clic droit sur l'aéronef posé : ils y embarquent.
        s.rectangle(ecran(&cibles(&unites, &aeronefs, None)), [-1.0, -1.0], [5.0, 1.0], false);
        assert_eq!(s.numeros(), [0, 1, 2]);
        let o = s.clic_droit(&unites, &aeronefs, Some(&c), BREST.offset([43.0, 0.0]), 1.5, None, None, None);
        assert_eq!(o, [(vec![0, 1, 2], Consigne::Embarquer { vehicule: 8 })]);
        // Sur un aéronef en vol, ou à côté : ils y vont.
        let p = BREST.offset([200.0, 0.0]);
        assert_eq!(
            s.clic_droit(&unites, &aeronefs, Some(&c), p, 1.5, None, None, None),
            [(vec![0, 1, 2], Consigne::Rejoindre { but: p })]
        );
        // Au treuil, on y monte aussi ; pas tant qu'il a une charge à déposer.
        let au_treuil = nh90(9, [200.0, 0.0], PhaseVol::Treuil);
        let embarquer = Consigne::Embarquer { vehicule: 9 };
        let o = s.clic_droit(&unites, &[au_treuil], Some(&c), p, 1.5, None, None, None);
        assert_eq!(o, [(vec![0, 1, 2], embarquer)]);
        let charge = AeronefVue { charge: Some(2), ..au_treuil };
        let o = s.clic_droit(&unites, &[charge], Some(&c), p, 1.5, None, None, None);
        assert_eq!(o, [(vec![0, 1, 2], Consigne::Rejoindre { but: p })]);
        assert_eq!((etat_aeronef(&au_treuil, false), etat_aeronef(&charge, false)), ("au treuil", "dépose sa charge"));
        // Avec l'aéronef choisi aussi : il y va et s'y pose.
        s.cliquer(&cibles(&unites, &aeronefs, None), BREST.offset([40.0, 0.0]), 1.5, true);
        let o = s.clic_droit(&unites, &aeronefs, Some(&c), p, 1.5, None, None, None);
        assert_eq!(o, [(vec![0, 1, 2], Consigne::Rejoindre { but: p }), (vec![8], Consigne::Rejoindre { but: p })]);
        // Sur un bâtiment : ils y entrent, lui se tient au-dessus ; avec une charge suspendue, il se pose à côté.
        let entrer = Consigne::Entrer { tile: BREST.tile, batiment: 42 };
        let b = Some((BREST.tile, 42));
        let o = s.clic_droit(&unites, &aeronefs, Some(&c), p, 1.5, None, b, None);
        assert_eq!(o, [(vec![0, 1, 2], entrer.clone()), (vec![8], entrer.clone())]);
        let charge = [AeronefVue { charge: Some(2), ..aeronefs[0] }];
        let o = s.clic_droit(&unites, &charge, Some(&c), p, 1.5, None, b, None);
        assert_eq!(o, [(vec![0, 1, 2], entrer), (vec![8], Consigne::Rejoindre { but: p })]);
    }

    #[test]
    fn vehicules_embarquer_rouler_debarquer() {
        use beta1_common::protocol::U_EN_MARCHE;
        let etat = Some(EN_ETAT);
        let vbci = UniteVue { vehicule: etat, ..u(10, 3, [30.0, 0.0]) };
        let leclerc = UniteVue { vehicule: etat, ..u(11, 2, [60.0, 0.0]) };
        let unites = [u(0, 0, [0.0, 0.0]), u(1, 1, [2.0, 0.0]), vbci, leclerc];
        let c = catalogue();
        let mut s = Selection::default();
        // Le rayon du véhicule compte : un clic à 3 m de son centre le choisit.
        s.cliquer(&cibles(&unites, &[], None), BREST.offset([33.0, 0.0]), 1.0, false);
        assert_eq!(s.numeros(), [10]);
        assert_eq!(s.contenants(&unites, &[]), [10]);
        // Soldats et VBCI choisis, clic droit sur le VBCI : les soldats y montent, le VBCI reste.
        s.rectangle(ecran(&cibles(&unites, &[], None)), [-1.0, -1.0], [31.0, 1.0], false);
        assert_eq!(s.numeros(), [0, 1, 10]);
        let o = s.clic_droit(&unites, &[], Some(&c), BREST.offset([31.0, 0.0]), 1.0, None, None, None);
        assert_eq!(o, [(vec![0, 1], Consigne::Embarquer { vehicule: 10 })]);
        // Sur le Leclerc (sans places) : ils y vont tous, en une formation.
        let p = BREST.offset([60.0, 0.0]);
        let o = s.clic_droit(&unites, &[], Some(&c), p, 1.0, None, None, None);
        assert_eq!(o, [(vec![0, 1, 10], Consigne::Rejoindre { but: p })]);
        // Sur un bâtiment : les soldats y entrent, le VBCI y va.
        let b = Some((BREST.tile, 42));
        let o = s.clic_droit(&unites, &[], Some(&c), p, 1.0, None, b, None);
        assert_eq!(
            o,
            [
                (vec![0, 1], Consigne::Entrer { tile: BREST.tile, batiment: 42 }),
                (vec![10], Consigne::Rejoindre { but: p })
            ]
        );
        // Un VBCI qui roule n'embarque personne.
        let roule = [unites[0], unites[1], UniteVue { drapeaux: U_EN_MARCHE, ..vbci }, leclerc];
        let p = BREST.offset([30.0, 0.0]);
        assert_eq!(
            s.clic_droit(&roule, &[], Some(&c), p, 1.0, None, None, None),
            [(vec![0, 1, 10], Consigne::Rejoindre { but: p })]
        );
    }

    #[test]
    fn selection_hors_de_vue() {
        let mut s = Selection::default();
        let mut k = Connues::default();
        let h = nh90(8, [0.0, 0.0], PhaseVol::Pose);
        let soldat = u(1, 0, [3.0, 0.0]);
        s.0.extend([1, 8]);
        k.retenir(&mut s, &Recu { unites: &[soldat], aeronefs: &[h], ..Recu::default() }, BREST);
        // Dézoom loin d'Ouessant : rien n'est vu, la sélection reste.
        let loin = BREST.offset([40_000.0, 0.0]);
        k.retenir(&mut s, &Recu::default(), loin);
        assert_eq!(s.numeros(), [1, 8]);
        assert_eq!(k.aeronefs(&[]), [h]);
        assert_eq!(k.unites(&[]), [soldat]);
        // Revenu près d'eux : le soldat n'est plus vu (à bord) et sort de la sélection.
        k.retenir(&mut s, &Recu { aeronefs: &[h], ..Recu::default() }, BREST);
        assert_eq!(s.numeros(), [8]);
        assert!(k.unites(&[]).is_empty());
        // Une formation choisie à bord d'un navire le reste, sans qu'on la voie.
        s.0.extend([20, 21]);
        k.retenir(&mut s, &Recu { aeronefs: &[h], embarquees: [20].into(), ..Recu::default() }, BREST);
        assert_eq!(s.numeros(), [8, 20]);
    }

    /// Un pont d'envol se vise en vue ou au loin, sa hauteur comptée ; un navire sans pont, jamais.
    #[test]
    fn le_pont_d_envol_sous_le_curseur() {
        use beta1_common::catalogue::{Contenu, PontEnvol, TypeNavire};
        let navire = |id: &str, pont| TypeNavire {
            id: id.into(),
            vitesse: 9.0,
            virage: 0.02,
            tirant_eau: 6.0,
            longueur: 200.0,
            largeur: 32.0,
            passagers: 0,
            colons: 0,
            vehicules: 0,
            embarcations: 0,
            lits: 0,
            embarcation: false,
            portee_bruit: 0.0,
            chargement: 0.0,
            charge: 0.0,
            cargaison: beta1_common::catalogue::Cargaison::Mixte,
            mer: 0.0,
            pont,
            propulsion: None,
            canon: None,
            armes: Vec::new(),
            hauteur_tir: 0.0,
            ravitailleur: None,
            souffle: [10.0, 30.0],
            allure_avarie: 0.5,
            reparation: beta1_common::catalogue::Reparation { cout: Vec::new(), duree: 60.0 },
        };
        let pont = Some(PontEnvol { hauteur: 15.6, spots: vec![[0.0, 8.0]], avions: false });
        let navires = vec![navire("ferry", None), navire("pha", pont)];
        let c = Catalogue::new(Contenu { navires, ..catalogue().contenu().clone() }).unwrap();
        let n = |numero, genre, x: f32| NavireVue {
            numero,
            genre,
            pos: BREST.offset([x, 0.0]),
            cap: 64,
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
        };
        let vus = [n(1, 1, 0.0), n(2, 0, 300.0)];
        let vise = |oeil: Option<[f32; 2]>, loin: &[PositionVue], x: f32, y: f32| {
            let oeil = oeil.map(|d| (BREST.offset(d), 500.0));
            pont_sous(BREST.offset([x, y]), (&vus, loin), Some(&c), 2.0, oeil, |_| None)
        };
        let sous = |x: f32, y: f32| vise(None, &[], x, y);
        // Cap au nord : 32 m de large, 200 m de long, et la hauteur du pont autour.
        assert_eq!(
            [sous(0.0, 90.0), sous(30.0, 0.0), sous(60.0, 0.0), sous(300.0, 0.0)],
            [Some(1), Some(1), None, None]
        );
        // De biais, vu de l'ouest : le pont cache la mer à l'est du navire, pas à l'ouest.
        let de_l_ouest = |x: f32| vise(Some([-1000.0, 0.0]), &[], x, 0.0);
        assert_eq!([de_l_ouest(0.0), de_l_ouest(40.0), de_l_ouest(-25.0)], [Some(1), Some(1), None]);
        assert_eq!([vise(Some([0.0, 0.0]), &[], 0.0, 0.0), vise(Some([0.0, 0.0]), &[], 25.0, 0.0)], [Some(1), None]);
        // Au loin, le navire n'est qu'une icône ; un navire sans pont, rien du tout.
        let loin = [(1, 1, 0.0), (3, 1, 9_000.0), (4, 0, 12_000.0)];
        let loin = loin.map(|(k, genre, x)| PositionVue::new(k, genre, Sorte::Navire, BREST.offset([x, 0.0])));
        let au_loin = |x: f32| vise(None, &loin, x, 0.0);
        assert_eq!([au_loin(9_050.0), au_loin(9_500.0), au_loin(12_000.0)], [Some(3), None, None]);
        assert_eq!(au_loin(60.0), None, "en vue, sa coque seule compte");
        // Posé sur le pont, ou en route vers lui : l'état le dit.
        let a = AeronefVue { pont: Some(1), ..nh90(8, [0.0, 0.0], PhaseVol::Pose) };
        assert_eq!(etat_aeronef(&a, false), "posé sur le pont");
        assert_eq!(etat_aeronef(&AeronefVue { phase: PhaseVol::Croisiere, ..a }, false), "va se poser sur le pont");
    }

    #[test]
    fn munition_choisie_jusqu_a_l_impact() {
        let m = MunitionVue {
            numero: 50,
            bombe: 0,
            pos: BREST,
            hauteur: 900,
            cap: 0,
            tireur: 7,
            but: BREST.offset([800.0, 0.0]),
            reste: 60,
        };
        let mut s = Selection::default();
        s.cliquer(&cibles_munitions(&[m], |_| Some(BREST.offset([10.0, 0.0]))), BREST.offset([30.0, 0.0]), 1.5, false);
        assert_eq!(s.numeros(), [50]);
        let mut k = Connues::default();
        k.retenir(&mut s, &Recu { munitions: &[m], ..Recu::default() }, BREST);
        assert_eq!(s.numeros(), [50]);
        // Impact : elle disparaît de l'état, et de la sélection.
        k.retenir(&mut s, &Recu::default(), BREST);
        assert!(s.0.is_empty());
    }

    #[test]
    fn un_navire_choisi_le_reste_en_haute_mer() {
        let navire = crate::commandement::tests::n(4, 1, 0.0);
        let (mut s, mut k) = (Selection([4].into()), Connues::default());
        k.retenir(&mut s, &Recu { navires: &[navire], ..Recu::default() }, BREST);
        assert_eq!(k.navires(&[]).len(), 1);
        // La vue est partie ailleurs : il reste où on l'a vu, tant qu'il n'a pas pris le large.
        let loin = BREST.offset([40_000.0, 0.0]);
        k.retenir(&mut s, &Recu::default(), loin);
        assert_eq!(k.navires(&[]).len(), 1);
        k.retenir(&mut s, &Recu { de_loin: [4].into(), au_large: [4].into(), ..Recu::default() }, loin);
        assert!(k.navires(&[]).is_empty(), "il n'est plus où on l'a vu");
        assert_eq!(s.numeros(), [4], "il reste choisi");
        assert_eq!(lointaines(&s, [], &[4].into()), [4]);
    }
}
