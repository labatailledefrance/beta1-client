//! Échelon montré sur la carte et le globe (C-02, D-01) : au cran choisi, les unités d'une même formation, ou d'un même
//! commandement, n'ont qu'une icône, posée sur l'une d'elles, avec leur nom et leur effectif ; comme un tableau de
//! supervision qu'on replie du serveur à la baie, puis au centre de données. Une unité sans formation à ce cran garde la
//! plus haute qu'elle a en dessous, et l'icône de chacune si elle n'en a pas. Logique pure, testée en natif ; le curseur
//! est dans [`crate::interface::echelons`]. Par groupement tactique ([`Par`]), celles d'un même groupement n'ont qu'une
//! icône, à son nom ; les autres suivent le curseur.
//!
//! Des milliers de positions arrivent toutes les deux secondes : les groupes ne se refont qu'avec elles, l'organigramme ou
//! le curseur ([`Echelons::tenir`]) ; à chaque image, seule la place des icônes se calcule ([`Echelons::amas`]).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::{Rect, Resource, Vec2};

use beta1_common::catalogue::{Catalogue, Echelon, IdCommandement};
use beta1_common::geo::TILE_SIZE;
use beta1_common::protocol::PositionVue;

use super::Amas;
use crate::organigramme::Organigramme;
use crate::organigramme::arbre::{Noeud, superieurs};
use crate::state::ClientState;
use crate::symboles::Symbole;
use crate::textes::Textes;

/// Cran du régiment ; au-dessus, les commandements.
const REGIMENT: u8 = 4;
/// L'organigramme change sans cesse au combat : seul à changer, il ne refait les groupes qu'à cette période (s).
const PERIODE: f32 = 1.0;
/// Les navires en haute mer se réunissent entre eux, comme ceux d'un territoire.
const AU_LARGE: u8 = u8::MAX;
/// Noms montrés au plus ; au-delà, l'effectif seul.
const NOMS_MAX: usize = 200;

/// Ce que réunit une icône, au choix du joueur.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Par {
    /// L'organigramme, au cran choisi.
    #[default]
    Organigramme,
    /// Les groupements tactiques (D-01) ; le reste, au cran choisi.
    Groupements,
}

/// Ce qui réunit les unités d'une icône.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Lien {
    Groupement(u32),
    Noeud(Noeud),
}

/// Où se lit la place d'une icône : celle d'un de ses membres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ancre {
    /// Sa dernière position reçue.
    Position(PositionVue),
    /// Un navire en haute mer, sur sa route.
    AuLarge(u32),
}

impl Ancre {
    fn numero(&self) -> u32 {
        match self {
            Ancre::Position(p) => p.numero,
            Ancre::AuLarge(n) => *n,
        }
    }
}

/// Une unité que la carte montre : sa place (m dans son territoire, degrés en haute mer) et son symbole.
#[derive(Debug, Clone, PartialEq)]
struct Membre {
    place: [f64; 2],
    symbole: Symbole,
    ancre: Ancre,
}

/// Ce que montre une icône : un groupement, une formation, un commandement, ou une unité qui n'en a pas à ce cran.
#[derive(Debug, Clone, PartialEq)]
struct Groupe {
    lien: Option<Lien>,
    /// Vide : une unité seule.
    nom: String,
    /// Toutes ses unités, celles qu'on ne voit pas comprises (à bord, dans un véhicule), croissantes : le clic les choisit.
    numeros: Arc<[u32]>,
    symbole: Symbole,
    ancre: Ancre,
}

/// Ce dont dépendent les groupes : les listes reçues et le curseur.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Etat {
    positions: u64,
    organigramme: u64,
    groupements: u64,
    cran: u8,
    par: Par,
}

/// Les groupes du cran choisi.
#[derive(Resource, Debug, Default)]
pub struct Echelons {
    /// Le plus haut cran qui existe : le curseur ne va pas au-delà.
    pub haut: u8,
    groupes: Vec<Groupe>,
    /// De quoi ils sont faits, et quand.
    fait: Option<(Etat, f32)>,
    /// Il y a des groupes à montrer.
    reunis: bool,
}

impl Echelons {
    /// Refait les groupes du cran `voulu` si le curseur, le choix ou une liste reçue a changé ; `maintenant` : l'heure (s).
    pub fn tenir(&mut self, s: &ClientState, textes: Option<&Textes>, (voulu, par): (u8, Par), maintenant: f32) {
        let etat = Etat {
            positions: s.version_positions,
            organigramme: s.organigramme.version(),
            groupements: s.groupements.version(),
            cran: voulu,
            par,
        };
        if let Some((fait, quand)) = self.fait {
            let organigramme_seul = Etat { organigramme: etat.organigramme, ..fait } == etat;
            if fait == etat || (organigramme_seul && maintenant - quand < PERIODE) {
                return;
            }
        }
        let c = s.catalogue.as_ref();
        let crans = c.map_or(Vec::new(), crans);
        self.haut = plus_haut(&s.organigramme, c, &crans);
        let cran = voulu.min(self.haut);
        self.reunis = cran > 0 || (par == Par::Groupements && !s.groupements.tous().is_empty());
        self.groupes = if self.reunis { reunir(s, textes, &crans, (cran, par)) } else { Vec::new() };
        self.fait = Some((etat, maintenant));
    }

    /// Des unités sont réunies : [`Self::amas`] dit les icônes, au lieu d'une par unité.
    pub fn reunissent(&self) -> bool {
        self.reunis
    }

    /// Icônes de l'écran : `ou` y place un membre (`None` : hors de l'écran), `mordue` dit si l'une de ces unités l'est ;
    /// celles à moins de `reunion` pixels n'en font qu'une, comme sans échelon ([`super::regrouper`]).
    pub fn amas(
        &self,
        ou: impl Fn(&Ancre) -> Option<Vec2>,
        mordue: impl Fn(&[u32]) -> bool,
        reunion: f32,
    ) -> Vec<Amas> {
        let vus = (0..).zip(&self.groupes);
        // Le rang du groupe tient lieu de numéro : le plus grand donne sa place à l'icône, et son nom.
        let mut points: Vec<(u32, Vec2, Symbole, bool)> =
            vus.filter_map(|(k, g)| Some((k, ou(&g.ancre)?, g.symbole, mordue(&g.numeros)))).collect();
        let mut amas = super::regrouper(&mut points, reunion);
        for a in &mut amas {
            let reunis: Vec<&Groupe> = a.numeros.iter().filter_map(|k| self.groupes.get(*k as usize)).collect();
            a.nom = nom_commun(&reunis);
            a.numeros = reunis.iter().flat_map(|g| g.numeros.iter().copied()).collect();
            // Sur le globe, la même formation peut y être deux fois, de deux territoires.
            a.numeros.sort_unstable();
            a.numeros.dedup();
        }
        desencombrer(&mut amas);
        amas
    }
}

/// Les groupes du cran `cran`, les plus grands d'abord : un par groupement s'ils se montrent, puis par nœud de l'organigramme,
/// et par territoire, chacun ayant sa carte ; `crans` : ceux des commandements.
fn reunir(s: &ClientState, textes: Option<&Textes>, crans: &[u8], (cran, par): (u8, Par)) -> Vec<Groupe> {
    let (o, c) = (&s.organigramme, s.catalogue.as_ref());
    let mut noeuds: BTreeMap<u32, Noeud> = BTreeMap::new();
    let mut unites: BTreeMap<Lien, Vec<u32>> = BTreeMap::new();
    let groupement = |u: u32| s.groupements.de(u).filter(|_| par == Par::Groupements);
    for (f, x) in &o.formations {
        if let Some(n) = reunion(o, c.map(|c| (c, crans)), *f, cran) {
            noeuds.insert(*f, n);
            let siennes = x.membres.cases().filter(|u| groupement(*u).is_none());
            unites.entry(Lien::Noeud(n)).or_default().extend(siennes);
        }
    }
    if par == Par::Groupements {
        unites.extend(s.groupements.tous().iter().map(|g| (Lien::Groupement(g.numero), g.unites.cases().collect())));
    }
    let mut membres: BTreeMap<(Lien, u8), Vec<Membre>> = BTreeMap::new();
    let mut groupes = Vec::new();
    for (territoire, m) in vus(s) {
        let numero = m.ancre.numero();
        let noeud = || o.formation_de(numero).and_then(|f| noeuds.get(&f)).map(|n| Lien::Noeud(*n));
        match groupement(numero).map(Lien::Groupement).or_else(noeud) {
            Some(n) => membres.entry((n, territoire)).or_default().push(m),
            None => groupes.push(Groupe {
                lien: None,
                nom: String::new(),
                numeros: Arc::from([numero]),
                symbole: m.symbole,
                ancre: m.ancre,
            }),
        }
    }
    let rangees = unites.into_iter().map(|(n, mut v)| {
        v.sort_unstable();
        (n, Arc::<[u32]>::from(v))
    });
    let unites: BTreeMap<Lien, Arc<[u32]>> = rangees.collect();
    for ((n, _), v) in membres {
        let Some((numeros, m)) = unites.get(&n).zip(au_centre(&v)) else { continue };
        groupes.push(Groupe {
            lien: Some(n),
            nom: match n {
                Lien::Groupement(g) => s.groupements.get(g).map_or_else(String::new, |g| g.nom.clone()),
                Lien::Noeud(n) => textes.map_or_else(String::new, |t| nom(s, t, n)),
            },
            numeros: Arc::clone(numeros),
            symbole: dominant(&v),
            ancre: m.ancre,
        });
    }
    groupes.sort_by_key(|g| (Reverse(g.numeros.len()), g.lien, g.ancre.numero()));
    groupes
}

/// Cran d'une formation de cet échelon. Un groupe naval, une escadrille ont le rang d'un régiment.
fn cran(e: Echelon) -> u8 {
    match e {
        Echelon::Equipe | Echelon::Groupe | Echelon::Patrouille => 1,
        Echelon::Section => 2,
        Echelon::Compagnie => 3,
        Echelon::Regiment | Echelon::GroupeNaval => REGIMENT,
    }
}

/// Cran de chaque commandement du catalogue : juste au-dessus du régiment si aucun autre n'en dépend, sinon un de plus que
/// le plus haut de ceux qui en dépendent.
fn crans(c: &Catalogue) -> Vec<u8> {
    let tous = c.commandements();
    let mut v = vec![REGIMENT + 1; tous.len()];
    for x in tous {
        let (mut haut, mut parent) = (REGIMENT + 1, x.parent);
        // Le catalogue refuse les boucles et les chaînes trop longues.
        while let Some(p) = parent.map(|p| usize::from(p.0)) {
            let (Some(y), Some(n)) = (tous.get(p), v.get_mut(p)) else { break };
            haut += 1;
            *n = haut.max(*n);
            parent = y.parent;
        }
    }
    v
}

/// Le plus haut cran où une formation connue a quelqu'un.
fn plus_haut(o: &Organigramme, c: Option<&Catalogue>, crans: &[u8]) -> u8 {
    let commandement = |regiment| crans.get(usize::from(superieurs(c?, regiment).last()?.0)).copied();
    let hauts = o.formations.values().map(|x| {
        let sommet = x.parent.is_none().then_some(x.regiment);
        sommet.and_then(commandement).unwrap_or(cran(x.echelon))
    });
    hauts.max().unwrap_or(0)
}

/// Ce qui réunit, au cran `voulu`, les membres directs de la formation `f` : la plus haute au-dessus d'elle, ou le plus haut
/// commandement (`c` : le catalogue et leurs crans), qui ne le dépasse pas. `None` : `f` elle-même le dépasse.
fn reunion(o: &Organigramme, c: Option<(&Catalogue, &[u8])>, f: u32, voulu: u8) -> Option<Noeud> {
    let chaine = o.chaine(f);
    let permise = |x: &u32| o.formations.get(x).is_some_and(|x| cran(x.echelon) <= voulu);
    let haute = chaine.iter().copied().take_while(permise).last()?;
    // Les commandements sont au-dessus du sommet seul.
    let sommet = chaine.last().filter(|x| **x == haute && voulu > REGIMENT).and_then(|x| o.formations.get(x));
    let commandement = c.zip(sommet).and_then(|((c, crans), x)| {
        let permis = |k: &IdCommandement| crans.get(usize::from(k.0)).is_some_and(|n| *n <= voulu);
        superieurs(c, x.regiment).into_iter().take_while(permis).last()
    });
    Some(commandement.map_or(Noeud::Formation(haute), |k| Noeud::Commandement(k.0)))
}

/// Tout ce que la carte montre, et le territoire de chacun.
fn vus(s: &ClientState) -> Vec<(u8, Membre)> {
    let (c, a) = (s.catalogue.as_ref(), s.affichage.as_ref());
    let tick = s.tick.unwrap_or_default();
    let partis: BTreeSet<u32> = s.haute_mer.au_large().map(|t| t.numero).collect();
    let au_large = s.haute_mer.au_large().map(|t| {
        let g = s.haute_mer.avancee(t, tick).pos;
        let place = [g.lon * g.lat.to_radians().cos(), g.lat];
        (AU_LARGE, Membre { place, symbole: Symbole::Navire, ancre: Ancre::AuLarge(t.numero) })
    });
    let proches = s.positions.iter().filter(|p| !partis.contains(&p.numero)).map(|p| {
        let pos = p.pos();
        let metres = |tile: i32, local: f32| f64::from(tile) * f64::from(TILE_SIZE) + f64::from(local);
        let place = [metres(pos.tile.ix, pos.local[0]), metres(pos.tile.iy, pos.local[1])];
        (p.tile.zone(), Membre { place, symbole: crate::symboles::symbole(c, a, p), ancre: Ancre::Position(*p) })
    });
    au_large.chain(proches).collect()
}

/// Le membre le plus proche de leur centre médian : quelques égarés ne l'emmènent pas au milieu de nulle part.
fn au_centre(v: &[Membre]) -> Option<&Membre> {
    let milieu = |k: usize| {
        let mut x: Vec<f64> = v.iter().map(|m| m.place[k]).collect();
        x.sort_unstable_by(f64::total_cmp);
        x.get(x.len() / 2).copied().unwrap_or_default()
    };
    let centre = [milieu(0), milieu(1)];
    let ecart = |m: &Membre| (m.place[0] - centre[0]).hypot(m.place[1] - centre[1]);
    v.iter().min_by(|a, b| ecart(a).total_cmp(&ecart(b)))
}

/// Le symbole du plus grand nombre ; à égalité, le plus marquant.
fn dominant(v: &[Membre]) -> Symbole {
    let mut comptes: BTreeMap<Symbole, u32> = BTreeMap::new();
    for m in v {
        *comptes.entry(m.symbole).or_default() += 1;
    }
    comptes.into_iter().max_by_key(|(s, n)| (*n, super::rang(*s))).map_or(Symbole::Infanterie, |x| x.0)
}

/// Nom d'une formation à côté de son icône, avec son régiment (« 2e compagnie, 2e REI »), ou sigle d'un commandement.
fn nom(s: &ClientState, textes: &Textes, n: Noeud) -> String {
    let (o, c) = (&s.organigramme, s.catalogue.as_ref());
    let f = match n {
        Noeud::Formation(f) => f,
        Noeud::Commandement(k) => {
            let x = c.and_then(|c| c.commandement(IdCommandement(k)));
            return x.map_or_else(String::new, |x| textes.texte(&format!("commandement-{}-sigle", x.id)));
        }
    };
    let nom = s.nom_de_formation(textes, f, false);
    let regiment = o.chaine(f).iter().find_map(|x| o.formations.get(x)?.regiment);
    let regiment = regiment.and_then(|r| c?.regiments().get(usize::from(r)));
    match regiment.map(|r| textes.texte(&format!("regiment-{}", r.id))).filter(|r| !nom.contains(r.as_str())) {
        Some(r) => format!("{nom}, {r}"),
        None => nom,
    }
}

/// Nom d'une icône qui réunit ces groupes, du plus grand au plus petit : celui du premier, et combien d'autres ; vide : que
/// des unités seules.
fn nom_commun(reunis: &[&Groupe]) -> String {
    let mut nommes: Vec<&Groupe> = reunis.iter().copied().filter(|g| !g.nom.is_empty()).collect();
    nommes.dedup_by_key(|g| g.lien);
    match nommes[..] {
        [] => String::new(),
        [seul] => seul.nom.clone(),
        [premier, ..] => format!("{} + {}", premier.nom, nommes.len() - 1),
    }
}

/// Ne laisse que les noms qui ne couvrent ni une icône ni un nom déjà mis, dans l'ordre ; les autres icônes ne disent que
/// leur effectif.
fn desencombrer(amas: &mut [Amas]) {
    let noms: Vec<String> = amas.iter_mut().map(|a| std::mem::take(&mut a.nom)).collect();
    let mut pris: Vec<Rect> = amas.iter().map(Amas::cadre).collect();
    let mut montres = 0;
    for (k, nom) in noms.into_iter().enumerate().filter(|(_, n)| !n.is_empty()) {
        if montres == NOMS_MAX {
            break;
        }
        amas[k].nom = nom;
        let cadre = amas[k].cadre();
        if pris.iter().enumerate().any(|(j, r)| j != k && !r.intersect(cadre).is_empty()) {
            amas[k].nom.clear();
        } else {
            pris[k] = cadre;
            montres += 1;
        }
    }
}

/// Nom du cran `k` du curseur. Au-dessus de la division, celui du seul commandement de ce rang, s'il est seul.
pub fn nom_du_cran(k: u8, c: Option<&Catalogue>, textes: Option<&Textes>) -> String {
    let connus = ["unité", "groupe", "section", "compagnie", "régiment", "brigade", "division"];
    if let Some(nom) = connus.get(usize::from(k)) {
        return (*nom).to_owned();
    }
    let seul = c.zip(textes).and_then(|(c, textes)| {
        let crans = crans(c);
        let mut du_rang = c.commandements().iter().zip(&crans).filter(|(_, n)| **n == k);
        let (x, _) = du_rang.next()?;
        du_rang.next().is_none().then(|| textes.texte(&format!("commandement-{}", x.id)))
    });
    seul.unwrap_or_else(|| "commandement".to_owned())
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::{Commandement, Contenu};
    use beta1_common::geo::{Pos, TileId};
    use beta1_common::protocol::Sorte;

    use super::*;
    use crate::commandement::tests::BREST;
    use crate::organigramme::tests::{armee, organigramme};

    /// L'armée de [`armee`] sur la carte, ses unités de 100 m en 100 m dans l'ordre : la compagnie (10-12, 20-22, 100-101),
    /// le groupe ad hoc (30), une unité sans formation (40), puis les navires (90-91), 5 km plus à l'est.
    fn partie() -> ClientState {
        let (c, organigramme) = armee();
        let a_terre = [10, 11, 12, 20, 21, 22, 30, 40, 100, 101];
        let en = |k: usize, x: f32| BREST.offset([k as f32 * 100.0 + x, 0.0]);
        let a_terre = (0..).zip(a_terre).map(|(k, n)| PositionVue::new(n, 0, Sorte::Unite, en(k, 0.0)));
        let en_mer = (0..).zip([90, 91]).map(|(k, n)| PositionVue::new(n, 0, Sorte::Navire, en(k, 5_000.0)));
        let positions = a_terre.chain(en_mer).collect();
        ClientState { catalogue: Some(c), organigramme, positions, version_positions: 1, ..ClientState::default() }
    }

    /// Icônes au cran `cran`, dix pixels par mètre : le nom et les unités de chacune.
    fn icones(s: &ClientState, cran: u8) -> Vec<(String, Vec<u32>)> {
        icones_par(s, cran, Par::Organigramme)
    }

    fn icones_par(s: &ClientState, cran: u8, par: Par) -> Vec<(String, Vec<u32>)> {
        let mut e = Echelons::default();
        e.tenir(s, Some(&Textes::default()), (cran, par), 0.0);
        let ou = |a: &Ancre| match a {
            Ancre::Position(p) => Some(Vec2::from(BREST.vector_to(p.pos())) * 10.0),
            Ancre::AuLarge(_) => None,
        };
        let mut v: Vec<_> = e.amas(ou, |_| false, 20.0).into_iter().map(|a| (a.nom, a.numeros)).collect();
        v.sort_by_key(|x| x.1[0]);
        v
    }

    #[test]
    fn un_commandement_est_au_dessus_de_ceux_qui_en_dependent() {
        let (c, o) = armee();
        let v = crans(&c);
        assert_eq!(v, [6, 5, 5], "l'état-major, la brigade, la marine");
        assert_eq!(plus_haut(&o, Some(&c), &v), 6);
        // Sans catalogue, le groupe naval ; sans navire, la compagnie ; sans rien, l'unité.
        assert_eq!([plus_haut(&o, None, &[]), plus_haut(&organigramme(), None, &[])], [4, 3]);
        assert_eq!(plus_haut(&Organigramme::default(), Some(&c), &v), 0);
    }

    #[test]
    fn chaque_cran_reunit_au_plus_haut_qui_ne_le_depasse_pas() {
        let (c, o) = armee();
        let v = crans(&c);
        let a = |f: u32, cran: u8| reunion(&o, Some((&c, v.as_slice())), f, cran);
        let (formation, commandement) = (Noeud::Formation, Noeud::Commandement);
        // Du groupe 2 : lui, sa section, sa compagnie ; pas de régiment ; sa brigade, l'état-major.
        let du_groupe = [formation(2), formation(1), formation(0), formation(0), commandement(1), commandement(0)];
        assert_eq!([1, 2, 3, 4, 5, 6].map(|k| a(2, k)), du_groupe.map(Some));
        // Les hommes de la compagnie même n'ont ni groupe ni section.
        assert_eq!([1, 2, 3].map(|k| a(0, k)), [None, None, Some(formation(0))]);
        // Le groupe naval : du rang du régiment, puis à la marine ; le groupe ad hoc reste ce qu'il est.
        assert_eq!([3, 4, 5].map(|k| a(6, k)), [None, Some(formation(6)), Some(commandement(2))]);
        assert_eq!(a(5, 6), Some(formation(5)));
    }

    #[test]
    fn une_icone_par_formation_avec_toutes_ses_unites() {
        let s = partie();
        let numeros = |cran| icones(&s, cran).into_iter().map(|x| x.1).collect::<Vec<_>>();
        let seules = |v: &[u32]| v.iter().map(|n| vec![*n]).collect::<Vec<_>>();
        let deux = [vec![10, 11, 12], vec![20, 21, 22]];
        assert_eq!(numeros(1), [&deux[..], &seules(&[30, 40, 90, 91, 100, 101])].concat());
        let compagnie = vec![10, 11, 12, 20, 21, 22, 100, 101];
        assert_eq!(numeros(3), [&[compagnie.clone()][..], &seules(&[30, 40, 90, 91])].concat());
        assert_eq!(numeros(5), [compagnie, vec![30], vec![40], vec![90, 91]]);
        // L'état-major a tout ce qui n'est pas seul ; au-delà, rien de plus.
        assert_eq!(numeros(6)[0].len(), 10);
        assert_eq!(numeros(6), numeros(200));
        let noms = |cran| icones(&s, cran).into_iter().map(|x| x.0).collect::<Vec<_>>();
        assert_eq!(noms(3)[..2], ["2e compagnie, regiment-regiment", "Groupe 5 · unité 0"]);
        assert_eq!(noms(5)[0], "commandement-brigade-sigle");
    }

    #[test]
    fn un_groupement_n_a_qu_une_icone_et_le_reste_suit_le_curseur() {
        let mut s = partie();
        // D'un groupe de la compagnie, d'une unité seule et d'un navire.
        s.groupements.recevoir(vec![crate::groupements::tests::groupement(1, "Armada", [20, 21, 40, 90])]);
        let par = |cran| icones_par(&s, cran, Par::Groupements);
        let armada = ("Armada".to_owned(), vec![20, 21, 40, 90]);
        assert!(par(0).contains(&armada) && par(0).len() == 9, "{:?}", par(0));
        let v = par(3);
        assert!(v.contains(&armada));
        assert!(v.iter().any(|x| x.1 == [10, 11, 12, 22, 100, 101]), "la compagnie, sans ceux du groupement : {v:?}");
        assert_eq!(icones(&s, 3)[0].1.len(), 8, "l'organigramme ne change pas");
    }

    #[test]
    fn l_icone_est_sur_un_membre_au_milieu_des_siens() {
        let la = |x: f64, symbole| {
            let p = PositionVue::new(x as u32, 0, Sorte::Unite, BREST);
            Membre { place: [x, 0.0], symbole, ancre: Ancre::Position(p) }
        };
        // Un égaré à 90 km ne l'emmène pas.
        let v = [0.0, 10.0, 25.0, 40.0, 90_000.0].map(|x| la(x, Symbole::Infanterie));
        assert_eq!(au_centre(&v).map(|m| m.place[0]), Some(25.0));
        assert_eq!(au_centre(&[]), None);
        // Le symbole du plus grand nombre, le plus marquant à égalité.
        let de = |s: &[Symbole]| dominant(&s.iter().map(|s| la(0.0, *s)).collect::<Vec<_>>());
        assert_eq!(de(&[Symbole::Infanterie, Symbole::Roues, Symbole::Infanterie]), Symbole::Infanterie);
        assert_eq!(de(&[Symbole::Infanterie, Symbole::Roues]), Symbole::Roues);
    }

    #[test]
    fn les_groupes_ne_se_refont_que_quand_il_le_faut() {
        let mut s = partie();
        let mut e = Echelons::default();
        let fait = |e: &Echelons| e.fait.unwrap().1;
        e.tenir(&s, None, (3, Par::Organigramme), 0.0);
        e.tenir(&s, None, (3, Par::Organigramme), 50.0);
        assert_eq!(fait(&e), 0.0, "rien n'a changé");
        e.tenir(&s, None, (2, Par::Organigramme), 50.0);
        assert_eq!(fait(&e), 50.0, "le curseur");
        s.version_positions += 1;
        e.tenir(&s, None, (2, Par::Organigramme), 50.1);
        assert_eq!(fait(&e), 50.1, "les positions");
        // L'organigramme seul : pas à chaque image.
        s.organigramme.recevoir(Vec::new());
        e.tenir(&s, None, (2, Par::Organigramme), 50.5);
        assert_eq!(fait(&e), 50.1);
        e.tenir(&s, None, (2, Par::Organigramme), 51.5);
        assert_eq!(fait(&e), 51.5);
    }

    #[test]
    fn un_nom_ne_couvre_ni_une_icone_ni_un_autre_nom() {
        let icone = |x: f32, y: f32, nom: &str| Amas {
            centre: Vec2::new(x, y),
            numeros: vec![1, 2],
            symbole: Symbole::Infanterie,
            mordue: false,
            nom: nom.to_owned(),
        };
        let mut v = [
            icone(100.0, 100.0, "2e REI"),
            icone(160.0, 100.0, "1er REC"),
            icone(100.0, 300.0, "9e BIMa"),
            icone(400.0, 300.0, ""),
        ];
        desencombrer(&mut v);
        // Le premier couvrirait l'icône du deuxième.
        assert_eq!(v.each_ref().map(|a| a.nom.as_str()), ["", "1er REC", "9e BIMa", ""]);
    }

    #[test]
    fn le_curseur_nomme_ses_crans() {
        let (c, _) = armee();
        let t = Textes::default();
        let nom = |k| nom_du_cran(k, Some(&c), Some(&t));
        assert_eq!([0, 3, 4, 5, 6].map(nom), ["unité", "compagnie", "régiment", "brigade", "division"]);
        assert_eq!(nom(7), "commandement");
        // Une chaîne plus haute : le seul de son rang donne son nom.
        let sous = |id: &str, parent: Option<u16>| Commandement {
            id: id.to_owned(),
            parent: parent.map(IdCommandement),
            rang: 0,
        };
        let commandements = vec![sous("brigade", Some(2)), sous("corps", None), sous("division", Some(1))];
        let c = Catalogue::new(Contenu { commandements, ..Contenu::default() }).unwrap();
        assert_eq!(crans(&c), [5, 7, 6]);
        assert_eq!(nom_du_cran(7, Some(&c), Some(&t)), "commandement-corps");
    }

    #[test]
    fn deux_territoires_ont_chacun_leur_icone() {
        let mut s = partie();
        // Deux hommes de la compagnie aux Antilles.
        let la = Pos { tile: TileId::from_zone(1, 700, 1600).unwrap(), local: [0.0, 0.0] };
        for p in s.positions.iter_mut().filter(|p| [100, 101].contains(&p.numero)) {
            *p = PositionVue::new(p.numero, 0, Sorte::Unite, la);
        }
        let mut e = Echelons::default();
        e.tenir(&s, None, (3, Par::Organigramme), 0.0);
        let compagnies: Vec<&Groupe> =
            e.groupes.iter().filter(|g| g.lien == Some(Lien::Noeud(Noeud::Formation(0)))).collect();
        assert_eq!(compagnies.len(), 2);
        assert!(compagnies.iter().all(|g| g.numeros.len() == 8), "un clic sur l'une ou l'autre la choisit entière");
        // L'une sur l'autre à l'écran, elle n'y est qu'une fois.
        let amas = e.amas(|_| Some(Vec2::ZERO), |_| false, 20.0);
        assert_eq!((amas.len(), amas[0].numeros.len()), (1, 12));
    }
}
