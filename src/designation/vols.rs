//! Se poser et décoller (B-07) : la piste en service ou le pont d'envol qu'un clic désigne, et ce que les aéronefs choisis
//! en font.
//!
//! La piste se vise d'elle-même, à tout zoom : sur la carte et le globe, où elle n'est qu'un anneau
//! ([`crate::interface`]), le curseur l'accroche de plus loin.

use beta1_common::catalogue::PontEnvol;
use beta1_common::geo::Pos;
use beta1_common::protocol::{Consigne, PisteVue};

use super::{Contexte, Geste, Objet, Prevision};
use crate::commandement::Ordre;
use crate::ordres::{self, Ordres};
use crate::pistes::{self, Choisi};
use crate::selection;

/// De combien une piste ou l'icône d'un navire se vise plus loin qu'une unité, en rayons du clic.
const PRISE: f32 = 2.4;

/// Ce que fait un clic : le geste, les ordres qu'il donne et ce qu'il vise ; ou pourquoi il ne fait rien.
type Vol = Result<(Geste, Ordres, Objet), &'static str>;

fn numeros(v: &[Choisi]) -> Vec<u32> {
    v.iter().map(|a| a.numero).collect()
}

impl Contexte<'_> {
    /// Aéronefs choisis, vus ou non.
    fn volants(&self) -> Vec<Choisi<'_>> {
        pistes::choisis(self.state, &self.sel.selection.0, &self.aeronefs)
    }

    /// Ceux qu'on ne connaît que par leur position, sur la carte ou le globe.
    pub(super) fn volants_de_loin(&self) -> Vec<u32> {
        let loin = |a: &&Choisi| self.aeronefs.iter().all(|x| x.numero != a.numero);
        self.volants().iter().filter(loin).map(|a| a.numero).collect()
    }

    /// L'un de ceux-là est un aéronef choisi.
    pub(super) fn volent(&self, qui: &[u32]) -> bool {
        self.volants().iter().any(|a| qui.contains(&a.numero))
    }

    /// Navire à pont d'envol sous `p`, en vue ou au loin.
    fn pont(&self, p: Pos) -> Option<(u32, &PontEnvol)> {
        let (s, c) = (self.state, self.state.catalogue.as_ref()?);
        let navires = (&s.navires[..], &s.positions[..]);
        let n = selection::pont_sous(p, navires, Some(c), self.rayon, self.oeil, |n| self.ex.position(n))?;
        Some((n, c.navires().get(usize::from(s.genre_navire(n)?))?.pont.as_ref()?))
    }

    /// Piste en service sous `p`.
    fn piste_sous(&self, p: Pos) -> Result<&PisteVue, &'static str> {
        let connues = &self.state.pistes;
        if connues.is_empty() {
            return Err("Aucune piste en service : il faut un emplacement d'avion bâti à côté d'une piste");
        }
        pistes::sous(connues, p, self.rayon * PRISE).ok_or("Choisir une piste en surbrillance")
    }

    /// Distance de `p` au navire `numero`, en vue ou au loin (m).
    fn jusqu_au_navire(&self, numero: u32, p: Pos) -> f32 {
        let s = self.state;
        let en_vue = || s.navires.iter().find(|x| x.numero == numero).map(|x| x.pos);
        let au_loin = || s.positions.iter().find(|x| x.numero == numero).map(|x| x.pos());
        self.ex.position(numero).or_else(en_vue).or_else(au_loin).map_or(f32::INFINITY, |x| x.distance(p))
    }

    /// Se poser : sur le pont d'envol qui est sous `p` ; un avion, sur la piste qui y est ; un hélicoptère, en `p`. De haut,
    /// un même clic touche un navire et une piste : un avion va au plus proche des deux où il se pose.
    fn se_poser(&self, p: Pos) -> Vol {
        let volants = self.volants();
        if volants.is_empty() {
            return Err("Choisir d'abord un avion ou un hélicoptère");
        }
        let (pont, piste) = (self.pont(p), self.piste_sous(p));
        let sans_avion = volants.iter().all(|a| a.voilure().is_none());
        let loin_de = |x: &PisteVue| x.piste.distance(x.reference.tile, p);
        if let Some((navire, dessous)) = pont
            && (sans_avion || piste.ok().is_none_or(|x| self.jusqu_au_navire(navire, p) <= loin_de(x)))
        {
            let prend: Vec<Choisi> = volants.iter().filter(|a| a.apponte(dessous)).copied().collect();
            if !prend.is_empty() {
                let ordres = vec![(numeros(&prend), Consigne::Embarquer { vehicule: navire })];
                return Ok((Geste::Apponter, ordres, Objet::Numero(navire)));
            }
        }
        let (avions, autres): (Vec<Choisi>, Vec<Choisi>) = volants.into_iter().partition(|a| a.voilure().is_some());
        let ailleurs = (numeros(&autres), Consigne::Rejoindre { but: p });
        if avions.is_empty() {
            return Ok((Geste::SePoser, vec![ailleurs], Objet::Sol(p)));
        }
        let sans_pont = "Aucun des avions choisis ne se pose sur ce pont d'envol";
        let piste = piste.map_err(|e| if pont.is_some() { sans_pont } else { e })?;
        if let Some(raison) = pistes::refus(piste, &avions) {
            return Err(pistes::sur_place(raison));
        }
        let mut ordres = vec![(numeros(&avions), Consigne::Rejoindre { but: piste.milieu() }), ailleurs];
        ordres.retain(|(n, _)| !n.is_empty());
        Ok((Geste::SePoser, ordres, Objet::Contour(pistes::contour(piste))))
    }

    /// Décoller : les avions posés partent tourner autour de la piste qui est sous `p`.
    fn decoller(&self, p: Pos) -> Vol {
        let avions = pistes::a_terre(self.volants());
        if avions.is_empty() {
            return Err("Aucun avion posé n'est choisi");
        }
        let piste = self.piste_sous(p)?;
        let ordres = pistes::decoller(&avions, &self.state.pistes, Some(piste.milieu()));
        Ok((Geste::Decoller, ordres, Objet::Contour(pistes::contour(piste))))
    }

    /// Ce que fait un clic en `p` tant que Se poser ou Décoller attend sa cible ; `None` : ni l'un ni l'autre.
    fn vol(&self, p: Pos) -> Option<Vol> {
        match self.saisie.viser? {
            Ordre::SePoser => Some(self.se_poser(p)),
            Ordre::Decoller => Some(self.decoller(p)),
            _ => None,
        }
    }

    /// Ce clic, tel que le curseur l'annonce.
    pub(super) fn prevoir_vol(&self, p: Pos) -> Option<Prevision> {
        let annoncer = |(geste, _, objet)| Prevision::gauche(geste, objet);
        Some(self.vol(p)?.map_or_else(Prevision::refus, annoncer))
    }

    /// Les ordres qu'il donne : aucun s'il est refusé.
    pub(crate) fn ordres_de_vol(&self, p: Pos) -> Option<Ordres> {
        Some(self.vol(p)?.map_or_else(|_| Vec::new(), |x| x.1))
    }

    /// S'il y a un pont d'envol sous `p`, les hélicoptères de ces ordres vont s'y poser au lieu de rejoindre le point, et
    /// sur un porte-avions les avions embarqués aussi.
    pub(super) fn apponter(&self, ordres: &mut Ordres, p: Pos) {
        let Some((vehicule, pont)) = self.pont(p) else { return };
        let volants = self.volants();
        let prend = |n: u32| volants.iter().any(|a| a.numero == n && a.apponte(pont));
        ordres::detourner(ordres, prend, || Some(Consigne::Embarquer { vehicule }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Extrapolees, SelectionRes};
    use crate::commandement::tests::{BREST, avec_heliportage, n};
    use crate::interface::saisie::SaisieOrdre;
    use crate::pistes::tests::{avec_avions, avion, piste};
    use crate::selection::tests::nh90;
    use crate::state::ClientState;
    use crate::terrain::Terrain;
    use beta1_common::protocol::{PhaseVol, PositionVue, RefusVol, Sorte};

    /// Un hélicoptère (8), un chasseur embarqué (9) et un gros porteur (10) posés, un hélicoptère au loin (18) ; un navire à
    /// pont d'envol en vue (31), où des `avions` se posent ou non, un autre au loin (32) ; une piste, pour des chasseurs.
    fn monde(avions: bool) -> ClientState {
        let mut c = avec_heliportage(true).contenu().clone();
        c.navires[1].pont.as_mut().unwrap().avions = avions;
        let loin = |numero, genre, sorte, x| PositionVue::new(numero, genre, sorte, BREST.offset([x, 0.0]));
        ClientState {
            catalogue: Some(avec_avions(c)),
            aeronefs: vec![nh90(8, [0.0, 0.0], PhaseVol::Pose), avion(9, 1, 50.0), avion(10, 2, 100.0)],
            navires: vec![n(31, 1, -700.0)],
            positions: vec![loin(18, 0, Sorte::Aeronef, 9_000.0), loin(32, 1, Sorte::Navire, 12_000.0)],
            pistes: vec![piste(0, 400.0)],
            ..ClientState::default()
        }
    }

    /// Ce qu'annonce un clic en (x, y), et les ordres qu'il donne à `choisis` ; sans ordre en attente, un clic droit.
    fn clic(s: &ClientState, choisis: &[u32], viser: Option<Ordre>, (x, y): (f32, f32)) -> (Geste, Ordres) {
        let selection = selection::Selection(choisis.iter().copied().collect());
        let sel = SelectionRes { selection, ..Default::default() };
        let saisie = SaisieOrdre { viser, ..Default::default() };
        let (ex, terrain, p) = (Extrapolees::default(), Terrain::default(), BREST.offset([x, y]));
        let ctx = Contexte::new(s, &sel, &saisie, &ex, &terrain, 10.0);
        (ctx.prevoir(p).geste, ctx.ordres_de_vol(p).unwrap_or_else(|| ctx.droit(p)))
    }

    #[test]
    fn un_avion_se_pose_sur_la_piste_qu_on_vise() {
        let mut s = monde(false);
        let poser = Some(Ordre::SePoser);
        let but = s.pistes[0].milieu();
        let la = (300.0, 430.0);
        // L'hélicoptère choisi avec lui se pose au point du clic.
        let a_cote = Consigne::Rejoindre { but: BREST.offset([la.0, la.1]) };
        let ordres = vec![(vec![9], Consigne::Rejoindre { but }), (vec![8], a_cote.clone())];
        assert_eq!(clic(&s, &[8, 9], poser, la), (Geste::SePoser, ordres));
        assert_eq!(clic(&s, &[8], poser, la), (Geste::SePoser, vec![(vec![8], a_cote)]));
        // La piste ne convient pas, ou il n'y en a pas : le jeu dit pourquoi, et rien ne part.
        let refus = Geste::Refus(pistes::sur_place(RefusVol::Emplacement));
        assert_eq!(clic(&s, &[10], poser, la), (refus, vec![]));
        assert_eq!(clic(&s, &[9], poser, (0.0, 0.0)), (Geste::Refus("Choisir une piste en surbrillance"), vec![]));
        assert!(matches!(clic(&s, &[], poser, la).0, Geste::Refus(_)));
        s.pistes.clear();
        assert!(matches!(clic(&s, &[9], poser, la).0, Geste::Refus(x) if x.starts_with("Aucune piste en service")));
    }

    #[test]
    fn un_pont_d_envol_se_vise_de_pres_et_de_loin() {
        let (s, porte_avions) = (monde(false), monde(true));
        let poser = Some(Ordre::SePoser);
        let (en_vue, au_loin) = ((-700.0, 0.0), (12_000.0, 0.0));
        let sur = |n: &[u32], vehicule| (Geste::Apponter, vec![(n.to_vec(), Consigne::Embarquer { vehicule })]);
        assert_eq!(clic(&s, &[8, 9], poser, en_vue), sur(&[8], 31));
        assert_eq!(clic(&porte_avions, &[8, 9, 10], poser, en_vue), sur(&[8, 9], 31));
        assert!(matches!(clic(&s, &[9], poser, en_vue), (Geste::Refus(_), o) if o.is_empty()));
        // Un navire au bord de la piste, tous deux sous le clic : l'avion va au plus proche où il se pose.
        let but = s.pistes[0].milieu();
        let sur_la_piste = (Geste::SePoser, vec![(vec![9], Consigne::Rejoindre { but })]);
        let a_quai = |mut s: ClientState| {
            s.navires[0].pos = BREST.offset([-600.0, 425.0]);
            s
        };
        let (s2, porte_avions) = (a_quai(monde(false)), a_quai(porte_avions));
        let (bord, coque) = ((-595.0, 405.0), (-600.0, 425.0));
        assert_eq!(clic(&s2, &[8], poser, bord), sur(&[8], 31));
        for ou in [bord, coque] {
            assert_eq!(clic(&s2, &[9], poser, ou), sur_la_piste, "aucun avion ne se pose sur ce pont");
        }
        assert_eq!(clic(&porte_avions, &[9], poser, bord), sur_la_piste);
        assert_eq!(clic(&porte_avions, &[9], poser, coque), sur(&[9], 31));
        // D'un clic droit de même, que l'hélicoptère ou le navire soient en vue ou au loin.
        for (choisi, ou, navire) in [(8, en_vue, 31), (18, en_vue, 31), (8, au_loin, 32), (18, au_loin, 32)] {
            assert_eq!(clic(&s, &[choisi], None, ou), sur(&[choisi], navire), "{choisi} vers {navire}");
        }
        let but = BREST.offset([3_000.0, 0.0]);
        let ailleurs = vec![(vec![18], Consigne::Rejoindre { but })];
        assert_eq!(clic(&s, &[18], None, (3_000.0, 0.0)), (Geste::Aller, ailleurs), "un seul ordre, au loin");
    }

    #[test]
    fn les_avions_poses_decollent_autour_de_la_piste_qu_on_vise() {
        let mut s = monde(false);
        let (decoller, la) = (Some(Ordre::Decoller), (0.0, 400.0));
        let partis = |s: &ClientState, n: &[u32]| {
            let (geste, ordres) = clic(s, n, decoller, la);
            assert_eq!(geste, Geste::Decoller);
            let [(qui, Consigne::Patrouiller(p))] = &ordres[..] else { panic!("{ordres:?}") };
            assert_eq!(p.centre, s.pistes[0].milieu());
            qui.clone()
        };
        assert_eq!(partis(&s, &[8, 9, 10]), [9, 10]);
        s.aeronefs[1].phase = PhaseVol::Croisiere;
        assert_eq!(partis(&s, &[8, 9, 10]), [10], "l'autre vole déjà");
        for n in [8, 9] {
            assert!(matches!(clic(&s, &[n], decoller, la), (Geste::Refus(_), o) if o.is_empty()));
        }
    }
}
