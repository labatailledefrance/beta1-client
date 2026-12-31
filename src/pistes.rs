//! Pistes en service (B-07) et aéronefs choisis, en logique pure : où se poser, d'où décoller, et pourquoi ce n'est pas
//! possible.
//!
//! Le serveur dit quelles pistes servent, ce qu'il en reste sous les cratères, leurs emplacements libres et si leur base est
//! tenue ([`PisteVue`]) : le client montre et refuse d'après elles, partout, que leurs tiles soient chargées ou non. Le
//! serveur reste juge, et dit ce qu'il refuse ([`RefusVol`]).

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::catalogue::{PontEnvol, TypeAeronef, VoilureFixe};
use beta1_common::geo::Pos;
use beta1_common::piste::{self, Piste, RefPiste};
use beta1_common::protocol::{AeronefVue, Consigne, Forme, Patrouille, PhaseVol, PisteVue, RefusVol, Sorte};

use crate::ordres::Ordres;
use crate::state::ClientState;

/// Rayon du cercle où tourne un avion qui vient de décoller (m), au moins et au plus.
const RAYONS: [f32; 2] = [3_000.0, 20_000.0];
/// Ce rayon, en rayons de son virage le plus serré : il tourne sans forcer.
const AISANCE: f32 = 1.5;
/// Un avion posé à moins de cette distance d'une piste est sur elle ou à ses emplacements (m).
const BASE: f32 = 3_000.0;

/// Un aéronef choisi, en vue ou au loin.
#[derive(Debug, Clone, Copy)]
pub struct Choisi<'a> {
    pub numero: u32,
    pub pos: Pos,
    pub genre: &'a TypeAeronef,
    /// Posé ; `None` : trop loin pour le savoir.
    pub pose: Option<bool>,
}

impl<'a> Choisi<'a> {
    /// Sa voilure, si c'est un avion.
    pub fn voilure(&self) -> Option<&'a VoilureFixe> {
        self.genre.voilure_fixe.as_ref()
    }

    /// Il se pose sur ce pont d'envol : un hélicoptère, ou un avion embarqué sur un porte-avions.
    pub fn apponte(&self, pont: &PontEnvol) -> bool {
        self.voilure().is_none_or(|f| pont.avions && f.embarque)
    }

    /// Rayon du cercle où il tourne après son décollage (m).
    fn cercle(&self) -> u16 {
        let virage = self.voilure().map_or(0.0, |f| self.genre.vitesse / f.virage.max(1e-3));
        (virage * AISANCE).clamp(RAYONS[0], RAYONS[1]) as u16
    }
}

/// Aéronefs parmi `choisis`, par numéro : `aeronefs`, ceux qu'on voit ou qu'on a vus, et ceux qu'une position seule montre
/// sur la carte ou le globe.
pub fn choisis<'a>(s: &'a ClientState, choisis: &BTreeSet<u32>, aeronefs: &[AeronefVue]) -> Vec<Choisi<'a>> {
    let Some(c) = &s.catalogue else { return Vec::new() };
    let genre = |g: u16| c.aeronefs().get(usize::from(g));
    let pres = aeronefs.iter().map(|a| (a.numero, a.genre, a.pos, Some(a.phase == PhaseVol::Pose)));
    let vus: BTreeSet<u32> = aeronefs.iter().map(|a| a.numero).collect();
    let loin = s.positions.iter().filter(|x| x.sorte == Sorte::Aeronef && !vus.contains(&x.numero));
    let tous = pres.chain(loin.map(|x| (x.numero, x.genre, x.pos(), None)));
    let mut v: Vec<Choisi> = tous
        .filter(|x| choisis.contains(&x.0))
        .filter_map(|(numero, g, pos, pose)| Some(Choisi { numero, pos, genre: genre(g)?, pose }))
        .collect();
    v.sort_by_key(|x| x.numero);
    v
}

/// Navires, en vue ou au loin, dont le pont d'envol prend l'un de ces aéronefs : numéro, type et position.
pub fn ponts(s: &ClientState, choisis: &[Choisi]) -> Vec<(u32, u16, Pos)> {
    let Some(c) = &s.catalogue else { return Vec::new() };
    let pont = |genre: u16| c.navires().get(usize::from(genre))?.pont.as_ref();
    let vus: BTreeSet<u32> = s.navires.iter().map(|n| n.numero).collect();
    let loin = s.positions.iter().filter(|x| x.sorte == Sorte::Navire && !vus.contains(&x.numero));
    let tous = s.navires.iter().map(|n| (n.numero, n.genre, n.pos)).chain(loin.map(|x| (x.numero, x.genre, x.pos())));
    tous.filter(|x| pont(x.1).is_some_and(|p| choisis.iter().any(|a| a.apponte(p)))).collect()
}

/// Piste en service sous `p`, à `rayon` m près : la plus proche.
pub fn sous(pistes: &[PisteVue], p: Pos, rayon: f32) -> Option<&PisteVue> {
    let bord = |x: &PisteVue| x.piste.distance(x.reference.tile, p) - x.piste.largeur / 2.0;
    let a_portee = pistes.iter().map(|x| (bord(x), x)).filter(|(d, _)| *d <= rayon);
    a_portee.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.reference.cmp(&b.1.reference))).map(|x| x.1)
}

/// Contour au sol d'une piste.
pub fn contour(x: &PisteVue) -> Vec<Pos> {
    x.piste.emprise(x.reference.tile).coins().to_vec()
}

/// Pourquoi aucun de ces avions ne peut se poser sur cette piste ; `None` : l'un d'eux au moins le peut.
pub fn refus(x: &PisteVue, avions: &[Choisi]) -> Option<RefusVol> {
    let mut premier = None;
    for f in avions.iter().filter_map(|a| a.voilure()) {
        premier = premier.or(Some(x.refus(f)?));
    }
    premier
}

/// Pourquoi le serveur refusera à un avion de voilure `f` de se poser en `p`, là où il chercherait la piste. `None` : il
/// l'acceptera, ou aucune piste n'est connue et il jugera.
fn refus_en(pistes: &[PisteVue], p: Pos, f: &VoilureFixe) -> Option<RefusVol> {
    if pistes.is_empty() {
        return None;
    }
    let utiles: Vec<(RefPiste, Piste)> =
        pistes.iter().map(|x| (x.reference, Piste { longueur: x.utile, ..x.piste })).collect();
    match piste::designee(utiles.iter().map(|(r, x)| (*r, x)), p, f) {
        Some(r) => pistes.iter().find(|x| x.reference == r)?.refus(f),
        None => Some(RefusVol::Piste),
    }
}

/// Retire des ordres de rejoindre (se poser, pour un avion) les avions que le serveur refusera ; rend la raison du premier
/// refus.
pub fn filtrer(ordres: &mut [(Vec<u32>, Consigne)], choisis: &[Choisi], pistes: &[PisteVue]) -> Option<RefusVol> {
    let mut premier = None;
    for (numeros, consigne) in ordres.iter_mut() {
        let Consigne::Rejoindre { but } = *consigne else { continue };
        numeros.retain(|n| {
            let voilure = choisis.iter().find(|a| a.numero == *n).and_then(|a| a.voilure());
            let refus = voilure.and_then(|f| refus_en(pistes, but, f));
            premier = premier.or(refus);
            refus.is_none()
        });
    }
    premier
}

/// Ceux de ces aéronefs qui ont à décoller : les avions posés, ou trop loin pour le savoir. Un hélicoptère part au premier
/// ordre de vol.
pub fn a_terre(choisis: Vec<Choisi<'_>>) -> Vec<Choisi<'_>> {
    choisis.into_iter().filter(|a| a.voilure().is_some() && a.pose != Some(false)).collect()
}

/// Ordres qui font décoller ces avions et tourner en cercle au-dessus de `autour` ; `None` : chacun autour de sa piste, ou
/// d'où il est s'il n'en a pas (un porte-avions). Ceux d'un même cercle le parcourent à la taille du plus ample.
pub fn decoller(avions: &[Choisi], pistes: &[PisteVue], autour: Option<Pos>) -> Ordres {
    let mut cercles: Vec<(Pos, u16, Vec<u32>)> = Vec::new();
    for a in avions {
        let centre = autour.unwrap_or_else(|| sous(pistes, a.pos, BASE).map_or(a.pos, PisteVue::milieu));
        match cercles.iter_mut().find(|x| x.0 == centre) {
            Some(x) => {
                x.1 = x.1.max(a.cercle());
                x.2.push(a.numero);
            }
            None => cercles.push((centre, a.cercle(), vec![a.numero])),
        }
    }
    let ordre = |(centre, rayon, numeros)| {
        (numeros, Consigne::Patrouiller(Patrouille { centre, rayon, axe: 0, forme: Forme::Cercle }))
    };
    cercles.into_iter().map(ordre).collect()
}

/// Un avion posé sans emplacement : il bloque sa piste.
pub fn bloque(a: &AeronefVue, avion: bool) -> bool {
    avion && a.phase == PhaseVol::Pose && a.emplacement.is_none()
}

/// Pourquoi un ordre de vol n'est pas exécuté, dans une phrase.
pub fn en_clair(r: RefusVol) -> &'static str {
    match r {
        RefusVol::Piste => "aucune piste en service assez longue près de ce point",
        RefusVol::Garnison => "la base n'a pas sa garnison",
        RefusVol::Emplacement => "aucun emplacement libre à son gabarit sur cette piste",
        RefusVol::Place => "aucune place où se poser près de ce point",
        RefusVol::Carburant => "pas assez de carburant pour partir",
    }
}

/// Pourquoi une piste ne convient pas, à côté du curseur qui la survole.
pub fn sur_place(r: RefusVol) -> &'static str {
    match r {
        RefusVol::Piste => "Piste trop courte pour ces avions, ou pas en dur",
        RefusVol::Garnison => "La base de cette piste n'a pas sa garnison",
        RefusVol::Emplacement => "Aucun emplacement libre à leur gabarit sur cette piste",
        RefusVol::Place => "Aucune place où se poser ici",
        RefusVol::Carburant => "Pas assez de carburant pour partir",
    }
}

/// Dit d'une seule annonce les ordres de vol que le serveur a refusés : une raison, et ceux qu'elle concerne. `nom` : celui
/// d'un aéronef. `None` : rien à dire.
pub fn dire_refus(refus: &[(u32, RefusVol)], nom: impl Fn(u32) -> String) -> Option<String> {
    let mut par: BTreeMap<RefusVol, BTreeMap<String, usize>> = BTreeMap::new();
    for (n, r) in refus.iter().copied().collect::<BTreeSet<_>>() {
        *par.entry(r).or_default().entry(nom(n)).or_default() += 1;
    }
    let combien = |(nom, n): (&String, &usize)| if *n > 1 { format!("{n} × {nom}") } else { nom.clone() };
    let phrase = |(r, noms): (&RefusVol, &BTreeMap<String, usize>)| {
        format!("{} : {}", noms.iter().map(combien).collect::<Vec<_>>().join(", "), en_clair(*r))
    };
    let phrases: Vec<String> = par.iter().map(phrase).collect();
    (!phrases.is_empty()).then(|| format!("Ordre refusé — {}", phrases.join(" · ")))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, contenu, n};
    use crate::selection::tests::nh90;
    use beta1_common::catalogue::{Catalogue, Contenu, Gabarit};
    use beta1_common::piste::Rang;
    use beta1_common::protocol::PositionVue;

    /// Voilure d'un avion qui roule `roulage` m.
    fn voilure(roulage: f32, gabarit: Gabarit) -> VoilureFixe {
        VoilureFixe {
            vitesse_min: 60.0,
            roulage,
            virage: 0.05,
            vitesse_roulage: 10.0,
            portee_bruit: 8000.0,
            gabarit,
            embarque: gabarit == Gabarit::Chasseur,
            sommaire: gabarit == Gabarit::GrosPorteur,
        }
    }

    /// Le contenu `c`, avec deux avions : le chasseur embarqué (type 1) et le gros porteur (type 2).
    pub(crate) fn avec_avions(mut c: Contenu) -> Catalogue {
        let avion = |id: &str, vitesse, voilure| TypeAeronef {
            id: id.into(),
            vitesse,
            voilure_fixe: Some(voilure),
            treuil: None,
            elingue: None,
            heliportage: None,
            ..c.aeronefs[0].clone()
        };
        let chasseur = avion("rafale-m", 250.0, voilure(450.0, Gabarit::Chasseur));
        let gros = avion("transall", 150.0, voilure(750.0, Gabarit::GrosPorteur));
        c.aeronefs.extend([chasseur, gros]);
        Catalogue::new(c).unwrap()
    }

    /// Avion de type `genre` posé à `x` m à l'est de Brest.
    pub(crate) fn avion(numero: u32, genre: u16, x: f32) -> AeronefVue {
        AeronefVue { genre, ..nh90(numero, [x, 0.0], PhaseVol::Pose) }
    }

    /// Piste en dur `k` de 1 200 m d'est en ouest, à `y` m au nord de Brest, qui a deux emplacements de chasseur libres.
    pub(crate) fn piste(k: usize, y: f32) -> PisteVue {
        let milieu = BREST.offset([0.0, y]).normalized();
        PisteVue {
            reference: RefPiste::dur(milieu.tile, k),
            piste: Piste { centre: milieu.local, axe: [1.0, 0.0], longueur: 1200.0, largeur: 30.0 },
            utile: 1200.0,
            libres: [2, 0],
            tenue: true,
        }
    }

    fn etat(aeronefs: Vec<AeronefVue>) -> ClientState {
        ClientState { catalogue: Some(avec_avions(contenu())), aeronefs, ..ClientState::default() }
    }

    #[test]
    fn les_choisis_de_pres_et_de_loin() {
        let mut s = etat(vec![nh90(8, [0.0, 0.0], PhaseVol::Croisiere), avion(9, 1, 50.0)]);
        let loin = BREST.offset([9_000.0, 0.0]);
        let position = |numero, genre, sorte| PositionVue::new(numero, genre, sorte, loin);
        s.positions = vec![
            position(9, 1, Sorte::Aeronef),
            position(10, 2, Sorte::Aeronef),
            position(11, 1, Sorte::Aeronef),
            position(12, 1, Sorte::Unite),
        ];
        let v = choisis(&s, &[8, 9, 10, 12].into(), &s.aeronefs);
        let vus: Vec<_> = v.iter().map(|a| (a.numero, a.voilure().is_some(), a.pose)).collect();
        assert_eq!(vus, [(8, false, Some(false)), (9, true, Some(true)), (10, true, None)]);
        // Un hélicoptère décolle de lui-même ; un avion trop loin est peut-être posé.
        assert_eq!(a_terre(v).iter().map(|a| a.numero).collect::<Vec<_>>(), [9, 10]);
    }

    #[test]
    fn une_piste_convient_si_un_avion_choisi_peut_s_y_poser() {
        let s = etat(vec![avion(9, 1, 0.0), avion(10, 2, 0.0)]);
        let v = choisis(&s, &[9, 10].into(), &s.aeronefs);
        let p = piste(0, 0.0);
        assert_eq!((refus(&p, &v), refus(&p, &v[..1])), (None, None));
        assert_eq!(refus(&p, &v[1..]), Some(RefusVol::Emplacement), "ses emplacements sont trop petits");
        let courte = PisteVue { utile: 400.0, ..p };
        assert_eq!(refus(&courte, &v), Some(RefusVol::Piste));
        assert_eq!(refus(&PisteVue { tenue: false, ..p }, &v), Some(RefusVol::Garnison));
    }

    #[test]
    fn la_piste_sous_le_curseur_est_la_plus_proche() {
        let pistes = [piste(0, 0.0), piste(1, 400.0)];
        let en = |x: f32, y: f32| sous(&pistes, BREST.offset([x, y]), 24.0).map(|x| x.reference);
        assert_eq!(en(500.0, 30.0), Some(pistes[0].reference), "au bord");
        assert_eq!(en(0.0, 410.0), Some(pistes[1].reference));
        assert_eq!((en(0.0, 200.0), en(700.0, 0.0)), (None, None));
        assert_eq!(contour(&pistes[0]).len(), 4);
    }

    #[test]
    fn un_ordre_de_se_poser_que_le_serveur_refusera_ne_part_pas() {
        let s = etat(vec![nh90(8, [0.0, 0.0], PhaseVol::Pose), avion(9, 1, 0.0), avion(10, 2, 0.0)]);
        let v = choisis(&s, &[8, 9, 10].into(), &s.aeronefs);
        let essai = |pistes: &[PisteVue], y: f32| {
            let mut o = vec![(vec![8, 9, 10], Consigne::Rejoindre { but: BREST.offset([0.0, y]) })];
            let raison = filtrer(&mut o, &v, pistes);
            (o.swap_remove(0).0, raison)
        };
        let pistes = [piste(0, 0.0)];
        // Le gros porteur n'a pas d'emplacement ; l'hélicoptère va partout.
        assert_eq!(essai(&pistes, 300.0), (vec![8, 9], Some(RefusVol::Emplacement)));
        assert_eq!(essai(&pistes, 20_000.0), (vec![8], Some(RefusVol::Piste)));
        // Trop entamée par les cratères : le serveur prend la suivante, assez longue.
        let entamee = [PisteVue { utile: 300.0, ..pistes[0] }, piste(1, 900.0)];
        assert_eq!(essai(&entamee, 0.0).0, [8, 9]);
        // Rien de reçu : il en jugera.
        assert_eq!(essai(&[], 0.0), (vec![8, 9, 10], None));
        // Les autres ordres ne changent pas.
        let mut o = vec![(vec![9], Consigne::Tenir)];
        assert_eq!((filtrer(&mut o, &v, &entamee[..1]), o[0].0.len()), (None, 1));
    }

    #[test]
    fn une_piste_sommaire_ne_sert_qu_aux_gros_porteurs() {
        let s = etat(vec![avion(9, 1, 0.0), avion(10, 2, 0.0)]);
        let v = choisis(&s, &[9, 10].into(), &s.aeronefs);
        let terre = piste(0, 0.0);
        let reference = RefPiste { rang: Rang::Sommaire(5), ..terre.reference };
        let terre = PisteVue { reference, libres: [0, 1], ..terre };
        assert_eq!((refus(&terre, &v[..1]), refus(&terre, &v[1..])), (Some(RefusVol::Piste), None));
    }

    #[test]
    fn ils_decollent_et_tournent_autour_d_une_piste() {
        let pistes = [piste(0, 0.0), piste(1, 30_000.0)];
        let ailleurs = AeronefVue { pos: BREST.offset([0.0, 90_000.0]), ..avion(12, 1, 0.0) };
        let au_nord = AeronefVue { pos: BREST.offset([80.0, 30_100.0]), ..avion(11, 2, 0.0) };
        let s = etat(vec![avion(9, 1, 100.0), avion(10, 2, 200.0), au_nord, ailleurs]);
        let v = a_terre(choisis(&s, &[9, 10, 11, 12].into(), &s.aeronefs));
        let cercles = |autour| {
            let ordres = decoller(&v, &pistes, autour);
            let cercle = |o: (Vec<u32>, Consigne)| match o.1 {
                Consigne::Patrouiller(p) => (o.0, p.centre, p.rayon),
                autre => panic!("{autre:?}"),
            };
            ordres.into_iter().map(cercle).collect::<Vec<_>>()
        };
        // 250 m/s pour 0,05 rad/s, et de l'aisance ; le gros porteur, plus lent, tournerait plus court.
        let (large, court) = (7_500, 4_500);
        assert_eq!(cercles(Some(pistes[1].milieu())), [(vec![9, 10, 11, 12], pistes[1].milieu(), large)]);
        // Sans piste désignée : chacun autour de la sienne, ou d'où il est.
        let chez_eux = [
            (vec![9, 10], pistes[0].milieu(), large),
            (vec![11], pistes[1].milieu(), court),
            (vec![12], ailleurs.pos, large),
        ];
        assert_eq!(cercles(None), chez_eux);
    }

    #[test]
    fn un_pont_d_envol_prend_les_helicopteres_et_un_porte_avions_ses_chasseurs() {
        let mut c = crate::commandement::tests::avec_heliportage(true).contenu().clone();
        let vus = |c: &Contenu| {
            let mut s = etat(vec![nh90(8, [0.0, 0.0], PhaseVol::Pose), avion(9, 1, 0.0), avion(10, 2, 0.0)]);
            s.catalogue = Some(avec_avions(c.clone()));
            s.navires = vec![n(30, 0, -400.0), n(31, 1, -700.0)];
            s.positions = vec![PositionVue::new(32, 1, Sorte::Navire, BREST.offset([9_000.0, 0.0]))];
            [8, 9, 10].map(|k| {
                let v = choisis(&s, &[k].into(), &s.aeronefs);
                ponts(&s, &v).iter().map(|x| x.0).collect::<Vec<_>>()
            })
        };
        assert_eq!(vus(&c), [vec![31, 32], vec![], vec![]]);
        c.navires[1].pont.as_mut().unwrap().avions = true;
        assert_eq!(vus(&c), [vec![31, 32], vec![31, 32], vec![]]);
    }

    #[test]
    fn les_refus_se_disent_d_une_seule_annonce() {
        let nom = |n: u32| if n < 10 { "Rafale M".to_owned() } else { "A400M".to_owned() };
        assert_eq!(dire_refus(&[], nom), None);
        let refus = [(1, RefusVol::Emplacement), (12, RefusVol::Emplacement), (2, RefusVol::Emplacement)];
        let attendu = "Ordre refusé — A400M, 2 × Rafale M : aucun emplacement libre à son gabarit sur cette piste";
        assert_eq!(dire_refus(&refus, nom).as_deref(), Some(attendu));
        // Dit deux fois du même, il ne compte qu'une fois ; chaque raison à part.
        let deux = dire_refus(&[(1, RefusVol::Carburant), (1, RefusVol::Carburant), (12, RefusVol::Garnison)], nom);
        let attendu =
            "Ordre refusé — A400M : la base n'a pas sa garnison · Rafale M : pas assez de carburant pour partir";
        assert_eq!(deux.as_deref(), Some(attendu));
    }

    #[test]
    fn chaque_raison_a_ses_mots() {
        for dit in [en_clair, sur_place] {
            assert_eq!(RefusVol::TOUS.map(dit).into_iter().collect::<BTreeSet<_>>().len(), RefusVol::TOUS.len());
        }
    }
}
