//! L'eau des pompiers et le jet d'un lance-flammes à l'écran (A-06), la poussière d'un effondrement ([`poussiere`]) et ce
//! qu'un coup de feu montre de près ([`coups`]).
//!
//! - **Jet** : un ruban en cloche, de la lance au point visé. Le serveur n'envoie qu'un tir par giclée : le jet coule
//!   jusqu'à la suivante, et son bout balaie jusqu'au nouveau point. Coupé, il finit sa course.
//! - **Largage** : chaque part d'eau ou de retardant est un voile qui s'ouvre en tombant, puis un nuage de gouttes au sol.
//! - **Tuyaux** au sol, en traits ; de loin, sur la carte, un largage aussi.
//!
//! Relevés ici à chaque image, en morceaux que [`rendu`] maille et dessine.

use beta1_common::catalogue::{Extinction, LargageEau, MunitionArme, TypeArme};
use beta1_common::protocol::{MunitionVue, TirVue};

use super::*;
use crate::state::ClientState;

mod coups;
mod poussiere;
mod rendu;

pub(super) use coups::Tire;
pub(super) use rendu::JetsPlugin;

/// Flèche d'un jet, en part de sa longueur.
const FLECHE: f32 = 0.12;
/// Temps que met le bout d'un jet pour balayer jusqu'à un nouveau point (s).
const BALAYAGE: f32 = 0.8;
/// Le motif d'un jet se répète après cette longueur d'eau écoulée (m).
const PERIODE: f64 = 1024.0;
/// Nuages de gouttes au bout d'un jet : combien à la fois, leur vie (s), leur rayon en part de la longueur du jet.
const GERBES: u32 = 2;
const VIE_GERBE: f64 = 0.9;
const RAYON_GERBE: f32 = 0.055;
/// Temps que met à retomber le nuage d'un largage (s).
const RETOMBE: f32 = 5.0;

/// Traînées d'un rideau en traits, de part et d'autre de son axe, et leur longueur (m).
const TRAINEES: i32 = 5;
const RIDEAU: f32 = 25.0;
/// Longueur d'un rideau à l'écran, au moins (pixels).
const PIXELS_RIDEAU: f32 = 10.0;

const TUYAU: Color = Color::srgb(0.62, 0.17, 0.13);
/// Hauteur d'un tuyau au-dessus du sol (m) ; longueur d'un de ses segments, de ses méandres, et leur ampleur.
const POSE: f32 = 0.08;
const SEGMENT: f32 = 1.5;
const MEANDRE: f32 = 14.0;
const MOU: f32 = 0.8;

/// Ce qui coule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Matiere {
    Eau,
    Retardant,
    Feu,
    Poussiere,
    /// D'un coup de feu.
    Eclair,
    Fumee,
    Laiton,
    Terre,
    Suie,
    Sang,
}

impl Matiere {
    /// Elle éclaire : la nuit ne l'assombrit pas.
    fn luit(self) -> bool {
        matches!(self, Matiere::Feu | Matiere::Eclair)
    }

    fn de(e: &Extinction) -> Matiere {
        if e.retardant { Matiere::Retardant } else { Matiere::Eau }
    }
}

/// Un morceau à dessiner, dans le repère du rendu.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    matiere: Matiere,
    forme: Forme,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Forme {
    /// De `de` à `vers`, entre les parts `queue` et `tete` du chemin ; `coule` : longueur d'eau déjà passée (m).
    Jet { de: Vec3, vers: Vec3, queue: f32, tete: f32, coule: f32 },
    /// Un voile qui tombe : le bas de son milieu, sa demi-largeur et sa demi-hauteur (m), la part de sa chute.
    Voile { bas: Vec3, demi: Vec2, chute: f32, graine: f32 },
    /// Des gouttes, ou de la poussière, en l'air : leur centre, leurs demi-axes (m), leur âge de 0 à 1.
    Nuage { centre: Vec3, demi: Vec2, age: f32, graine: f32 },
    /// Un motif face à la caméra : son centre, ses demi-axes (m), son âge de 0 à 1.
    Motif { motif: Motif, centre: Vec3, demi: Vec2, age: f32, graine: f32 },
    /// Une flaque posée au sol ; `age` : ce qui s'en est effacé, de 0 à 1.
    Flaque { centre: Vec3, normale: Vec3, rayon: f32, age: f32, graine: f32 },
}

/// Ce que montre un panneau ; le nombre est son genre dans le shader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Motif {
    Eclair = 4,
    Gouttes = 5,
    Plein = 6,
}

/// Un jet : le dernier tir de sa lance, et le point que visait celui d'avant. Heures du serveur (s).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Jet {
    tir: TirVue,
    recu: f64,
    avant: Pos,
    /// Il sort de la lance de `debut` à `fin`.
    debut: f64,
    fin: f64,
    /// En m/s.
    vitesse: f32,
    matiere: Matiere,
}

impl Jet {
    /// Où tombe le jet à l'heure `s`.
    fn bout(&self, s: f64) -> Pos {
        let x = crate::nombres::lisse(0.0, BALAYAGE, (s - self.recu) as f32);
        let v = self.avant.vector_to(self.tir.vers());
        self.avant.offset([v[0] * x, v[1] * x]).normalized()
    }

    /// Parts du chemin, long de `longueur` m, entre lesquelles il y a de l'eau à l'heure `s`.
    fn parcours(&self, s: f64, longueur: f32) -> [f32; 2] {
        [self.fin, self.debut].map(|t| ((s - t) as f32 * self.vitesse / longueur.max(0.1)).clamp(0.0, 1.0))
    }

    /// Sa queue est arrivée.
    fn fini(&self, s: f64) -> bool {
        (s - self.fin) as f32 * self.vitesse > self.tir.de.distance(self.tir.vers()) + f32::from(self.tir.hauteur)
    }
}

/// Ce qui sort en jet d'une arme : l'eau d'une lance, le carburant d'un lance-flammes ; `None` : un projectile.
fn matiere(a: &TypeArme, m: &MunitionArme) -> Option<Matiere> {
    if a.indirect.is_some() || m.vitesse <= 0.0 {
        return None;
    }
    let feu = || (m.incendiaire && a.rafale[1] > 1).then_some(Matiere::Feu);
    m.extinction.as_ref().map(Matiere::de).or_else(feu)
}

/// Une part de largage : où elle tombe, le rayon qu'elle couvre (m).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Part {
    but: Pos,
    rayon: f32,
    matiere: Matiere,
    vue: bool,
}

/// D'où part un jet : l'arme et sa munition, à cette place.
type Lance = (TileId, [u32; 2], u16, u8);

/// Jets et largages suivis d'une image à l'autre, et leurs morceaux à dessiner.
#[derive(Resource, Default)]
pub(super) struct Jets {
    coulent: BTreeMap<Lance, Jet>,
    /// Parts en vol, par numéro de munition.
    en_vol: BTreeMap<u32, Part>,
    /// Parts tombées, et quand (s de jeu).
    tombees: Vec<(Part, f32)>,
    coups: coups::Coups,
    pieces: Vec<Piece>,
}

impl Jets {
    /// Rien à dessiner, tant qu'on n'ajoute rien.
    pub(super) fn vider(&mut self) {
        self.pieces.clear();
    }

    /// Le tir `t` est-il dessiné en jet ?
    pub(super) fn dessine(a: &TypeArme, m: &MunitionArme) -> bool {
        matiere(a, m).is_some()
    }

    /// Suit les jets des tirs reçus, à l'heure `serveur` (s).
    fn suivre(&mut self, etat: &ClientState, serveur: f64) {
        let Some(c) = &etat.catalogue else { return };
        for (t, recu) in &etat.tirs {
            let arme = c.armes().get(usize::from(t.arme)).zip(crate::state::munition_tir(c, t));
            let Some((a, m, matiere)) = arme.and_then(|(a, m)| Some((a, m, matiere(a, m)?))) else { continue };
            let recu = crate::horloge::secondes(*recu);
            let fin = recu + crate::pompiers::giclee(a);
            let neuf = Jet { tir: *t, recu, avant: t.vers(), debut: recu, fin, vitesse: m.vitesse, matiere };
            let lance = (t.de.tile, t.de.local.map(f32::to_bits), t.arme, t.munition);
            let j = self.coulent.entry(lance).or_insert(neuf);
            if recu > j.fin {
                *j = neuf;
            } else if recu > j.recu {
                *j = Jet { avant: j.bout(recu), debut: j.debut, ..neuf };
            }
        }
        self.coulent.retain(|_, j| !j.fini(serveur));
    }

    /// Les jets à l'heure `serveur` (s) ; `depart` : la bouche de la lance d'un tir vers un point ; `pt` : un point au sol
    /// dans le repère du rendu.
    pub(super) fn couler(
        &mut self,
        etat: &ClientState,
        serveur: f64,
        depart: impl Fn(&TirVue, Vec3) -> Vec3,
        pt: &impl Fn(Pos) -> Vec3,
    ) {
        self.suivre(etat, serveur);
        for j in self.coulent.values() {
            let vers = pt(j.bout(serveur));
            let de = depart(&j.tir, vers);
            let longueur = de.distance(vers);
            let [queue, tete] = j.parcours(serveur, longueur);
            if longueur < 0.5 || tete <= queue {
                continue;
            }
            let coule = (serveur * f64::from(j.vitesse) % PERIODE) as f32;
            self.pieces.push(Piece { matiere: j.matiere, forme: Forme::Jet { de, vers, queue, tete, coule } });
            if tete >= 1.0 && j.matiere != Matiere::Feu {
                self.pieces.extend(gerbe(vers, longueur, serveur).map(|forme| Piece { matiere: j.matiere, forme }));
            }
        }
    }

    /// La part `m` d'un largage `e`, en `c`, à `h` m du sol.
    pub(super) fn larguer(&mut self, m: &MunitionVue, c: Vec3, h: f32, e: &LargageEau) {
        let (rayon, matiere) = (e.extinction.rayon, Matiere::de(&e.extinction));
        self.en_vol.insert(m.numero, Part { but: m.but, rayon, matiere, vue: true });
        let chute = (1.0 - h / e.hauteur.max(1.0)).clamp(0.0, 1.0);
        let demi = rayon * Vec2::new(0.7 + 0.5 * chute, 0.9 + 0.6 * chute);
        let graine = (m.numero % 89) as f32 * 2.7;
        self.pieces.push(Piece { matiere, forme: Forme::Voile { bas: c, demi, chute, graine } });
    }

    /// Une fois les parts en vol relevées : celles qui n'y sont plus sont tombées, leurs gouttes retombent. `jeu` : le temps
    /// du jeu (s).
    pub(super) fn retomber(&mut self, jeu: f32, pt: &impl Fn(Pos) -> Vec3) {
        let Jets { en_vol, tombees, pieces, .. } = self;
        en_vol.retain(|_, p| {
            let vue = std::mem::take(&mut p.vue);
            if !vue {
                tombees.push((*p, jeu));
            }
            vue
        });
        tombees.retain(|(_, t)| (0.0..RETOMBE).contains(&(jeu - t)));
        pieces.extend(tombees.iter().map(|(p, t)| {
            let age = (jeu - t) / RETOMBE;
            let demi = p.rayon * (1.1 + 0.5 * age) * Vec2::new(1.0, 0.55);
            let centre = pt(p.but) + Vec3::Z * 0.5 * demi.y;
            let forme = Forme::Nuage { centre, demi, age, graine: p.but.local[0] % 97.0 };
            Piece { matiere: p.matiere, forme }
        }));
    }
}

/// Gouttes qui rejaillissent en `vers`, au bout d'un jet de `longueur` m, à l'heure `s` : les unes naissent quand les autres
/// retombent.
fn gerbe(vers: Vec3, longueur: f32, s: f64) -> impl Iterator<Item = Forme> {
    (0..GERBES).map(move |k| {
        let vies = s / VIE_GERBE + f64::from(k) / f64::from(GERBES);
        let (age, graine) = (vies.fract() as f32, (vies.floor() % 97.0) as f32 * 3.1);
        let demi = longueur * RAYON_GERBE * (0.6 + 0.7 * age) * Vec2::new(1.0, 0.75);
        Forme::Nuage { centre: vers + Vec3::Z * 0.4 * demi.y, demi, age, graine }
    })
}

/// Point d'un jet en cloche de `depart` à `vers`, à la part `x` (0 à 1) de son chemin.
fn cloche(depart: Vec3, vers: Vec3, x: f32) -> Vec3 {
    depart.lerp(vers, x) + Vec3::Z * (4.0 * FLECHE * depart.distance(vers) * x * (1.0 - x))
}

/// Points d'un tuyau posé au sol de `de` à `a` : il serpente, droit à ses deux bouts.
fn serpentin(de: Pos, a: Pos) -> impl Iterator<Item = Pos> {
    let v = de.vector_to(a);
    let longueur = v[0].hypot(v[1]).max(0.1);
    let n = (longueur / SEGMENT).ceil() as u32;
    (0..=n).map(move |k| {
        let x = k as f32 / n as f32;
        let ecart = MOU * (x * longueur / MEANDRE * std::f32::consts::TAU).sin() * 4.0 * x * (1.0 - x) / longueur;
        de.offset([v[0] * x - v[1] * ecart, v[1] * x + v[0] * ecart]).normalized()
    })
}

/// Tuyaux des équipes qui éteignent ([`crate::pompiers::tuyaux`]) ; `pt` : un point au sol dans le repère du rendu.
pub(super) fn tuyaux(state: &ClientState, pt: &impl Fn(Pos) -> Vec3, gizmos: &mut Gizmos) {
    let deroules = state.catalogue.as_ref().map(|c| crate::pompiers::tuyaux(&state.unites, c));
    for [engin, equipe] in deroules.into_iter().flatten() {
        gizmos.linestrip(serpentin(engin, equipe).map(|p| pt(p) + Vec3::Z * POSE), TUYAU);
    }
}

/// De loin, sur la carte, une part `e` d'un largage en `c`, le long de `avant` : des traînées écartées de son rayon de part
/// et d'autre (`cote`). `echelle` : mètres par pixel.
pub(super) fn rideau(gizmos: &mut Gizmos, c: Vec3, (avant, cote): (Vec3, Vec3), e: &Extinction, echelle: f32) {
    let longueur = RIDEAU.max(PIXELS_RIDEAU * echelle);
    let teinte = rendu::teinte(Matiere::de(e));
    for k in -TRAINEES..=TRAINEES {
        let x = k as f32 / TRAINEES as f32;
        let queue = c - avant * longueur + cote * (0.3 * x * e.rayon);
        // Les bords, moins denses, traînent derrière le milieu.
        let tete = c - avant * (0.3 * longueur * x * x) + cote * (x * e.rayon);
        gizmos.line(queue, tete, teinte.with_alpha(0.75 - 0.45 * x.abs()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;

    #[test]
    fn un_jet_en_cloche() {
        let (a, b) = (Vec3::new(0.0, 0.0, 2.0), Vec3::new(40.0, 0.0, 0.0));
        assert_eq!((cloche(a, b, 0.0), cloche(a, b, 1.0)), (a, b));
        let haut = cloche(a, b, 0.5).z;
        assert!((haut - 1.0 - FLECHE * a.distance(b)).abs() < 1e-3, "{haut}");
    }

    #[test]
    fn un_tuyau_va_de_l_engin_a_l_equipe() {
        for d in [[0.0, 0.0], [0.4, 0.0], [30.0, -40.0]] {
            let a = BREST.offset(d);
            let points: Vec<Pos> = serpentin(BREST, a).collect();
            assert!(points[0].distance(BREST) < 0.01 && points[points.len() - 1].distance(a) < 0.01, "{d:?}");
            assert!(points.windows(2).all(|w| w[0].distance(w[1]) < 1.4 * SEGMENT));
        }
    }

    /// L'état d'un client qui a reçu ces tirs : (rang de l'arme, écart visé, tick).
    fn etat(tirs: &[(u16, [f32; 2], u64)]) -> ClientState {
        let tir = |&(arme, vers, tick): &(u16, [f32; 2], u64)| {
            (TirVue::new(BREST, 0.0, BREST.offset(vers), false, arme, 0).unwrap(), tick)
        };
        ClientState {
            catalogue: Some(crate::chargeurs::tests::armes()),
            tirs: tirs.iter().map(tir).collect(),
            ..ClientState::default()
        }
    }

    #[test]
    fn la_lance_coule_d_une_giclee_a_l_autre() {
        use crate::chargeurs::tests::{FUSIL, LANCE};
        let mut j = Jets::default();
        let mut e = etat(&[(LANCE, [30.0, 0.0], 0), (FUSIL, [30.0, 0.0], 0)]);
        j.suivre(&e, 0.0);
        assert_eq!(j.coulent.len(), 1, "une balle n'est pas un jet");
        let jet = *j.coulent.values().next().unwrap();
        // Il atteint son but, puis n'est coupé qu'après la pause de la lance.
        let vol = 30.0 / jet.vitesse;
        assert_eq!(jet.parcours(0.0, 30.0), [0.0, 0.0]);
        assert!((jet.parcours(f64::from(vol) / 2.0, 30.0)[1] - 0.5).abs() < 1e-3);
        assert_eq!(jet.parcours(jet.fin, 30.0), [0.0, 1.0]);
        assert!((jet.parcours(jet.fin + f64::from(vol) / 2.0, 30.0)[0] - 0.5).abs() < 1e-3, "sa queue finit sa course");
        // La giclée suivante, ailleurs : le même jet, dont le bout balaie.
        let suivante = (jet.fin * f64::from(TICKS_PER_SECOND)) as u64;
        let quand = crate::horloge::secondes(suivante);
        e.tirs.push(etat(&[(LANCE, [0.0, 30.0], suivante)]).tirs[0]);
        j.suivre(&e, quand);
        let jet = *j.coulent.values().next().unwrap();
        assert_eq!((j.coulent.len(), jet.debut), (1, 0.0));
        assert!(jet.bout(quand).distance(BREST.offset([30.0, 0.0])) < 0.2);
        assert!(jet.bout(quand + f64::from(BALAYAGE)).distance(BREST.offset([0.0, 30.0])) < 0.2);
        // Plus de tir : il s'arrête.
        e.tirs.clear();
        j.suivre(&e, jet.fin + 2.0 * f64::from(vol));
        assert!(j.coulent.is_empty());
    }

    #[test]
    fn un_jet_arrive_eclabousse() {
        let e = etat(&[(crate::chargeurs::tests::LANCE, [30.0, 0.0], 0)]);
        let pt = |p: Pos| Vec2::from(BREST.vector_to(p)).extend(0.0);
        let mut j = Jets::default();
        for (s, pieces) in [(0.1, 1), (2.0, 1 + GERBES as usize)] {
            j.vider();
            j.couler(&e, s, |_, _| Vec3::Z, &pt);
            assert_eq!(j.pieces.len(), pieces, "{s} s");
        }
    }

    #[test]
    fn une_part_tombee_laisse_un_nuage() {
        let extinction = Extinction { rayon: 9.0, duree: 30.0, retardant: true };
        let largage = LargageEau { extinction, litres: 500.0, hauteur: 40.0 };
        let m = MunitionVue { numero: 3, bombe: 0, tireur: 1, pos: BREST, hauteur: 200, cap: 0, but: BREST, reste: 20 };
        let mut j = Jets::default();
        let pt = |_: Pos| Vec3::ZERO;
        j.larguer(&m, Vec3::Z * 20.0, 20.0, &largage);
        j.retomber(10.0, &pt);
        assert!(matches!(j.pieces[..], [Piece { forme: Forme::Voile { chute: 0.5, .. }, .. }]), "{:?}", j.pieces);
        let nuage = |j: &mut Jets, jeu| {
            j.vider();
            j.retomber(jeu, &pt);
            j.pieces.first().map(|p| p.matiere)
        };
        assert_eq!(nuage(&mut j, 11.0), Some(Matiere::Retardant));
        assert_eq!(nuage(&mut j, 11.0 + RETOMBE), None);
    }
}
