//! Un coup de feu vu de près (E-01) : l'éclair à la bouche et sa lueur la nuit, la fumée que le vent emporte, la douille
//! éjectée ; où il frappe, la terre qu'il soulève, le sang de celui qu'il abat et la flaque qu'il laisse, ou l'éclatement
//! d'un obus. Le traceur est dessiné à part (`dessin`), les explosions aussi ([`crate::explosions`]).
//!
//! Tout est borné : les [`COUPS_MAX`] coups les plus proches de l'œil, chaque détail à la distance où il se voit encore.
//! Mode épilepsie (C-08) : ni éclair ni lueur, la fumée seule.

use super::*;
use crate::app::dessin::FUMEE_SOUS;
use crate::nombres::lisse;
use crate::options::Graphismes;
use crate::options::effets::Effet;
use crate::rendu::Soleil;
use crate::state::{StateRes, TempsDuJeu};

/// Coups et flaques à la fois, les plus proches.
const COUPS_MAX: usize = 96;
const FLAQUES_MAX: usize = 64;
/// Rien au-delà de cette distance de l'œil (m).
const PORTEE: f32 = 500.0;

/// Un éclair dure tant (s) ; deux coups du même tick ne partent pas ensemble : de tant au plus.
const ECLAIR: f32 = 0.07;
const DECALAGE: f32 = 0.045;
/// Demi-côté de l'éclair d'un fusil (m), et au moins, en part de la distance à l'œil.
const DEMI_ECLAIR: f32 = 0.17;
const FINESSE: f32 = 0.0016;
/// Fumée d'un fusil, douille en l'air, sang, terre : leur vie (s).
const FUMEE: f32 = 0.9;
const DOUILLE: f32 = 0.6;
const SANG: f32 = 0.5;
const TERRE: f32 = 0.8;
/// Fumée et terre d'un obus qui éclate (s).
const ECLATEMENT: f32 = 2.6;
/// Une flaque s'étend, puis s'efface (s).
const FLAQUE: f32 = 50.0;
const ETALEMENT: f32 = 5.0;
/// Distances de l'œil où se voient encore la douille, le sang, une flaque, la terre (m).
const VOIR_DOUILLE: f32 = 22.0;
const VOIR_SANG: f32 = 120.0;
const VOIR_FLAQUE: f32 = 70.0;
const VOIR_TERRE: f32 = 180.0;
/// Au-dessus de cette taille, le coup est un obus ou une roquette.
const OBUS: f32 = 3.0;

/// Lueurs d'éclairs à la fois, la nuit ; portée de celle d'un fusil (m).
const LUEURS: usize = 4;
const PORTEE_LUEUR: f32 = 14.0;

/// Taille d'un coup, en fois celui d'un fusil : ce que son arme montre à la bouche.
fn taille(a: &TypeArme, m: &MunitionArme) -> f32 {
    match (m.rayon_effet > 0.0, a.tourelle, a.servie.is_some()) {
        (true, ..) if m.vitesse < FUMEE_SOUS => OBUS,
        (true, ..) => 7.0,
        (_, true, _) => 1.8,
        (.., true) => 1.4,
        _ => 1.0,
    }
}

/// Un coup parti, tant qu'il en reste quelque chose à voir.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Coup {
    de: Pos,
    vers: Pos,
    /// Bouche au-dessus de `de`, point touché au-dessus de `vers` (m).
    bouche: Vec3,
    touche: Vec3,
    /// Quand il part et quand il frappe (s, heure du serveur).
    depart: f64,
    arrivee: f64,
    taille: f32,
    /// Rayon de son éclatement (m) ; 0 : une balle.
    rayon: f32,
    abat: bool,
    graine: f32,
}

impl Coup {
    /// Fini : plus rien n'en reste.
    fn fini(&self, s: f64) -> bool {
        let reste = if self.taille >= OBUS { ECLATEMENT } else { TERRE };
        s > self.arrivee.max(self.depart + f64::from(self.fumee())) + f64::from(reste)
    }

    /// Vie de sa fumée (s).
    fn fumee(&self) -> f32 {
        FUMEE * self.taille.sqrt()
    }
}

/// Du sang au sol, sous celui qu'on vient d'abattre.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Flaque {
    ou: Pos,
    /// Pente du sol sous elle.
    normale: Vec3,
    rayon: f32,
    debut: f64,
    graine: f32,
}

/// Une lueur d'éclair à cette image : où, et sa force (1 : un fusil, au plus vif).
type Eclat = (Vec3, f32);

/// Les coups dont il reste quelque chose, et ce qu'ils éclairent.
#[derive(Default)]
pub(super) struct Coups {
    coups: Vec<Coup>,
    flaques: Vec<Flaque>,
    /// Dernier tick dont les tirs ont été relevés.
    tick: u64,
    /// Coups relevés : leur numéro fait leur graine.
    nombre: u32,
    lueurs: Vec<Eclat>,
}

/// Un tir relevé par le dessin des traceurs : sa bouche au-dessus du tireur et le point visé au-dessus de son sol (m).
pub(in crate::app) struct Tire<'a> {
    pub tir: &'a TirVue,
    pub arme: &'a TypeArme,
    pub munition: &'a MunitionArme,
    pub bouche: Vec3,
    pub touche: Vec3,
}

impl Jets {
    /// Les tirs reçus après le tick rendu sont neufs ; `tick` : celui de l'état dessiné.
    pub(in crate::app) fn relever(&mut self, tick: u64) -> u64 {
        std::mem::replace(&mut self.coups.tick, tick)
    }

    /// Un tir neuf, à l'heure `serveur` (s) ; `pt` : un point au sol dans le repère du rendu.
    pub(in crate::app) fn tirer(&mut self, t: Tire, serveur: f64, pt: &impl Fn(Pos) -> Vec3) {
        let c = &mut self.coups;
        c.nombre = c.nombre.wrapping_add(1);
        let graine = (c.nombre.wrapping_mul(2_654_435_761) >> 16) as f32 / 65_536.0;
        let vers = t.tir.vers();
        let route = pt(vers) + t.touche - pt(t.tir.de) - t.bouche;
        let (dir, taille) = (route.normalize_or_zero(), taille(t.arme, t.munition));
        // Le bout du canon : devant celui qui tire.
        let devant = if taille >= 7.0 { 5.5 } else { 0.8 * taille.min(1.5) };
        let depart = serveur + f64::from(DECALAGE * graine);
        let coup = Coup {
            de: t.tir.de,
            vers,
            bouche: t.bouche + dir * devant.min(0.5 * route.length()),
            touche: t.touche,
            depart,
            arrivee: depart + f64::from(route.length() / t.munition.vitesse.max(1.0)),
            taille,
            rayon: t.munition.rayon_effet,
            abat: t.tir.abat,
            graine: 97.0 * graine,
        };
        c.coups.push(coup);
        if coup.abat && taille < OBUS {
            let ou = vers.offset((dir.truncate() * 0.4).to_array());
            let pente = |d: [f32; 2]| pt(ou.offset(d)) - pt(ou);
            let normale = pente([1.0, 0.0]).cross(pente([0.0, 1.0])).normalize_or(Vec3::Z);
            let (rayon, debut) = (0.4 + 0.45 * graine, coup.arrivee + 0.5);
            c.flaques.push(Flaque { ou, normale, rayon, debut, graine: coup.graine });
        }
    }
}

impl Coups {
    /// Oublie ce qui est fini à l'heure `s`, puis ce qui est le plus loin de l'œil.
    fn trier(&mut self, s: f64, loin: impl Fn(Pos) -> f32) {
        self.coups.retain(|c| !c.fini(s) && loin(c.de).min(loin(c.vers)) < PORTEE);
        if self.coups.len() > COUPS_MAX {
            let distance = |c: &Coup| loin(c.de).min(loin(c.vers));
            self.coups.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
            self.coups.truncate(COUPS_MAX);
        }
        self.flaques.retain(|f| s - f.debut < f64::from(FLAQUE) && loin(f.ou) < PORTEE);
        if self.flaques.len() > FLAQUES_MAX {
            let trop = self.flaques.len() - FLAQUES_MAX;
            self.flaques.drain(..trop);
        }
    }
}

/// Ce qu'il faut pour dessiner les coups d'une image.
struct Image<'a, F> {
    /// Heure du serveur (s).
    s: f64,
    oeil: Vec3,
    vent: Vec3,
    /// Un point au sol dans le repère du rendu.
    pt: &'a F,
    sang: bool,
    doux: bool,
}

fn nuage(matiere: Matiere, centre: Vec3, demi: Vec2, age: f32, graine: f32) -> Piece {
    Piece { matiere, forme: Forme::Nuage { centre, demi, age, graine } }
}

fn motif(matiere: Matiere, motif: Motif, centre: Vec3, demi: Vec2, age: f32, graine: f32) -> Piece {
    Piece { matiere, forme: Forme::Motif { motif, centre, demi, age, graine } }
}

impl<F: Fn(Pos) -> Vec3> Image<'_, F> {
    /// Les morceaux du coup `c`, ajoutés à `pieces` ; sa lueur, s'il est dans son éclair.
    fn coup(&self, c: &Coup, pieces: &mut Vec<Piece>) -> Option<Eclat> {
        let (de, vers) = ((self.pt)(c.de) + c.bouche, (self.pt)(c.vers) + c.touche);
        let dir = (vers - de).normalize_or_zero();
        let (age, frappe) = ((self.s - c.depart) as f32, (self.s - c.arrivee) as f32);
        let loin = de.distance(self.oeil);
        self.fumee(c, (de, dir), (age, loin), pieces);
        if c.taille < OBUS && loin < VOIR_DOUILLE && (0.0..DOUILLE).contains(&age) {
            pieces.push(self.douille(c, (de, dir), age, loin));
        }
        let lueur = self.eclair(c, (de, dir), (age, loin), pieces);
        if frappe >= 0.0 {
            self.impact(c, (vers, dir), (frappe, vers.distance(self.oeil)), pieces);
        }
        lueur
    }

    /// L'éclair à la bouche : une étoile, et une langue de feu dans l'axe, de près.
    fn eclair(&self, c: &Coup, (de, dir): (Vec3, Vec3), (age, loin): (f32, f32), p: &mut Vec<Piece>) -> Option<Eclat> {
        let part = age / (ECLAIR * c.taille.powf(0.3));
        if self.doux || !(0.0..1.0).contains(&part) {
            return None;
        }
        let demi = (DEMI_ECLAIR * c.taille).max(FINESSE * loin);
        p.push(motif(Matiere::Eclair, Motif::Eclair, de + dir * 0.4 * demi, Vec2::splat(demi), part, c.graine));
        if loin < 60.0 * c.taille {
            let vers = de + dir * 3.0 * demi;
            let forme = Forme::Jet { de, vers, queue: 0.0, tete: 1.0, coule: c.graine };
            p.push(Piece { matiere: Matiere::Feu, forme });
        }
        Some((de, (1.0 - part * part) * c.taille.sqrt()))
    }

    /// La fumée, qui sort avec la balle, puis que le vent emporte.
    fn fumee(&self, c: &Coup, (de, dir): (Vec3, Vec3), (age, loin): (f32, f32), p: &mut Vec<Piece>) {
        let part = age / c.fumee();
        if (0.0..1.0).contains(&part) && loin < 60.0 * c.taille {
            let elan = part.sqrt();
            let centre = de + dir * 0.7 * c.taille * elan + (self.vent * 0.5 + Vec3::Z * 0.25) * age;
            let demi = c.taille * (0.10 + 0.34 * elan) * Vec2::new(1.0, 0.85);
            p.push(nuage(Matiere::Fumee, centre, demi, part, c.graine));
        }
    }

    /// La douille, éjectée à droite, qui retombe.
    fn douille(&self, c: &Coup, (de, dir): (Vec3, Vec3), age: f32, loin: f32) -> Piece {
        let droite = dir.cross(Vec3::Z).normalize_or(Vec3::X);
        let elan = droite * (1.5 + c.graine % 1.0) + Vec3::Z * 1.8 - dir * 0.3;
        let mut ou = de - dir * 0.55 + elan * age - Vec3::Z * 4.9 * age * age;
        ou.z = ou.z.max((self.pt)(c.de).z + 0.02);
        let demi = Vec2::new(0.012, 0.02).max(Vec2::splat(0.0005 * loin));
        // Elle tourne : une fois large, une fois longue.
        let demi = if (age * 24.0 + c.graine) % 2.0 < 1.0 { demi } else { Vec2::new(demi.y, demi.x) };
        motif(Matiere::Laiton, Motif::Plein, ou, demi, 0.0, c.graine)
    }

    /// Ce qu'il fait où il frappe, `age` s après.
    fn impact(&self, c: &Coup, (ou, dir): (Vec3, Vec3), (age, loin): (f32, f32), p: &mut Vec<Piece>) {
        if c.taille >= OBUS {
            return self.eclatement(c, ou, age, p);
        }
        if c.abat {
            let part = age / SANG;
            if self.sang && part < 1.0 && loin < VOIR_SANG {
                // La balle l'entraîne derrière lui.
                let centre = ou + Vec3::Z * 0.35 + dir * 1.1 * part.sqrt() - Vec3::Z * 1.6 * age * age;
                let demi = c.taille.sqrt() * (0.10 + 0.34 * part.sqrt());
                p.push(nuage(Matiere::Sang, centre, Vec2::splat(demi), part, c.graine));
                let gerbe = centre + dir * 0.3;
                p.push(motif(Matiere::Sang, Motif::Gouttes, gerbe, Vec2::splat(1.9 * demi), part, c.graine));
            }
            return;
        }
        let part = age / TERRE;
        if part < 1.0 && loin < VOIR_TERRE {
            // Elle passe à côté et frappe le sol derrière.
            let derriere = (dir.truncate() * (0.6 + 2.4 * (c.graine % 1.0))).to_array();
            let sol = (self.pt)(c.vers.offset(derriere));
            let demi = c.taille.sqrt() * Vec2::new(0.08 + 0.18 * part.sqrt(), 0.16 + 0.42 * part.sqrt());
            p.push(nuage(Matiere::Terre, sol + Vec3::Z * 0.7 * demi.y, demi, part, c.graine));
        }
    }

    /// Un obus éclate : un éclair, puis la terre et la fumée qui retombent.
    fn eclatement(&self, c: &Coup, ou: Vec3, age: f32, p: &mut Vec<Piece>) {
        let rayon = c.rayon.clamp(2.0, 14.0);
        let eclair = age / (1.6 * ECLAIR);
        if !self.doux && eclair < 1.0 {
            let demi = Vec2::splat(0.28 * rayon);
            p.push(motif(Matiere::Eclair, Motif::Eclair, ou + Vec3::Z * 0.3, demi, eclair, c.graine));
        }
        for k in 0..4u8 {
            let part = age / (ECLATEMENT * (0.6 + 0.13 * f32::from(k)));
            if part >= 1.0 {
                continue;
            }
            let sens = Vec2::from_angle(c.graine + 1.7 * f32::from(k));
            let demi = rayon * (0.10 + 0.26 * part.sqrt()) * Vec2::new(1.0, 1.15);
            let ecart = sens.extend(0.0) * 0.28 * rayon * part.sqrt();
            let centre = ou + ecart + self.vent * 0.4 * age + Vec3::Z * (0.8 * demi.y + 0.3 * rayon * part);
            let matiere = if k % 2 == 0 { Matiere::Terre } else { Matiere::Suie };
            p.push(nuage(matiere, centre, demi, part, c.graine + 5.0 * f32::from(k)));
        }
    }

    /// Une flaque, qui s'étend, puis s'efface.
    fn flaque(&self, f: &Flaque) -> Option<Piece> {
        let age = (self.s - f.debut) as f32;
        let centre = (self.pt)(f.ou) + f.normale * 0.02;
        let vue = self.sang && age > 0.0 && centre.distance(self.oeil) < VOIR_FLAQUE;
        let rayon = f.rayon * (0.35 + 0.65 * lisse(0.0, ETALEMENT, age));
        let age = lisse(0.8 * FLAQUE, FLAQUE, age);
        let forme = Forme::Flaque { centre, normale: f.normale, rayon, age, graine: f.graine };
        vue.then_some(Piece { matiere: Matiere::Sang, forme })
    }
}

/// Ajoute aux jets de l'image les coups dont il reste quelque chose, sur le relief seulement, et relève leurs lueurs.
pub(super) fn lever(
    (etat, ex, jeu): (Res<StateRes>, Res<Extrapolees>, Res<TempsDuJeu>),
    (vue, globe, terrain): (Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    (fenetres, cameras): (Query<&Window>, Query<&Transform, With<CameraPrincipale>>),
    (graphismes, acces): (Res<Graphismes>, Res<crate::accessibilite::Accessibilite>),
    mut jets: ResMut<Jets>,
) {
    let Jets { coups, pieces, .. } = &mut *jets;
    coups.lueurs.clear();
    if coups.coups.is_empty() && coups.flaques.is_empty() {
        return;
    }
    let (Some(v), Ok(camera)) = (&vue.0, cameras.single()) else { return };
    let s = ex.heure_serveur(jeu.0).unwrap_or(crate::horloge::secondes(etat.0.tick_unites));
    let oeil = camera.translation;
    let ici = v.position([oeil.x, oeil.y]);
    coups.trier(s, |p| ici.distance(p));
    let pres = v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= crate::relief::VISIBLE;
    if globe.actif() || !pres {
        return;
    }
    let [x, y] = etat.0.meteo.vent_ms();
    let image = Image {
        s,
        oeil,
        vent: Vec3::new(x, y, 0.0).clamp_length_max(8.0),
        pt: &|p| sol(v, Some(&terrain), p),
        sang: graphismes.effets.a(Effet::Sang),
        doux: acces.epilepsie,
    };
    // Les flaques d'abord : tout le reste passe devant.
    pieces.extend(coups.flaques.iter().filter_map(|f| image.flaque(f)));
    coups.lueurs.extend(coups.coups.iter().filter_map(|c| image.coup(c, pieces)));
    coups.lueurs.sort_by(|a, b| a.0.distance(oeil).total_cmp(&b.0.distance(oeil)));
    coups.lueurs.truncate(LUEURS);
}

/// La lampe d'un éclair, éteinte tant que personne ne tire.
#[derive(Component)]
pub(super) struct Lampe(usize);

/// Allume la nuit autour des éclairs les plus proches.
pub(super) fn eclairer(
    mut commands: Commands,
    jets: Res<Jets>,
    soleil: Query<&DirectionalLight, With<Soleil>>,
    mut lampes: Query<(&Lampe, &mut PointLight, &mut Transform, &mut Visibility)>,
) {
    let lueurs = &jets.coups.lueurs;
    if lampes.is_empty() {
        if !lueurs.is_empty() {
            let lampe = || PointLight { color: Color::srgb(1.0, 0.72, 0.4), intensity: 0.0, ..default() };
            (0..LUEURS).for_each(|k| {
                commands.spawn((Lampe(k), lampe(), Transform::default(), Visibility::Hidden));
            });
        }
        return;
    }
    // En plein jour, le soleil l'emporte.
    let nuit = 1.0 - lisse(0.25, 0.7, crate::rendu::clarte(&soleil));
    for (Lampe(k), mut lampe, mut place, mut vue) in &mut lampes {
        let Some((ou, force)) = lueurs.get(*k).filter(|_| nuit > 0.0) else {
            vue.set_if_neq(Visibility::Hidden);
            continue;
        };
        vue.set_if_neq(Visibility::Inherited);
        place.translation = *ou;
        lampe.range = PORTEE_LUEUR * force.max(0.5);
        lampe.intensity = crate::mobilier::flux(2.0) * force * nuit;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;

    const FUSIL: Coup = Coup {
        de: BREST,
        vers: Pos { local: [50.0, 0.0], ..BREST },
        bouche: Vec3::new(0.8, 0.0, 1.4),
        touche: Vec3::new(0.0, 0.0, 1.1),
        depart: 10.0,
        arrivee: 10.1,
        taille: 1.0,
        rayon: 0.0,
        abat: false,
        graine: 7.3,
    };

    fn plat(p: Pos) -> Vec3 {
        let v = BREST.vector_to(p);
        Vec3::new(v[0], v[1], 0.0)
    }

    /// Ce qu'on voit du coup `c` à l'heure `s`, à 10 m de lui : (matière, forme), et sa lueur.
    fn vu(c: &Coup, s: f64, doux: bool) -> (Vec<Matiere>, Option<Eclat>) {
        let image = Image { s, oeil: Vec3::new(0.0, -10.0, 2.0), vent: Vec3::X, pt: &plat, sang: true, doux };
        let mut pieces = Vec::new();
        let lueur = image.coup(c, &mut pieces);
        (pieces.iter().map(|p| p.matiere).collect(), lueur)
    }

    #[test]
    fn un_coup_eclaire_fume_puis_frappe() {
        let (debut, lueur) = vu(&FUSIL, 10.01, false);
        assert!([Matiere::Eclair, Matiere::Feu, Matiere::Fumee, Matiere::Laiton].iter().all(|m| debut.contains(m)));
        assert!(lueur.is_some_and(|(ou, f)| ou.distance(Vec3::new(0.8, 0.0, 1.4)) < 1e-3 && f > 0.9));
        // L'éclair passé, la balle soulève la terre ; ou le sang de celui qu'elle abat.
        let (apres, lueur) = vu(&FUSIL, 10.2, false);
        assert!(lueur.is_none() && !apres.contains(&Matiere::Eclair) && apres.contains(&Matiere::Terre), "{apres:?}");
        let (abattu, _) = vu(&Coup { abat: true, ..FUSIL }, 10.2, false);
        assert_eq!(abattu.iter().filter(|m| **m == Matiere::Sang).count(), 2, "{abattu:?}");
        assert!(vu(&FUSIL, 9.99, false).0.is_empty(), "pas encore parti");
        assert!(FUSIL.fini(12.0) && !FUSIL.fini(10.5));
    }

    #[test]
    fn un_obus_eclate() {
        let obus = Coup { taille: 7.0, rayon: 8.0, ..FUSIL };
        let (m, _) = vu(&obus, 10.15, false);
        assert!(m.contains(&Matiere::Eclair) && m.contains(&Matiere::Suie) && !m.contains(&Matiere::Laiton), "{m:?}");
    }

    #[test]
    fn sans_eclair_en_mode_epilepsie() {
        for (s, c) in [(10.01, FUSIL), (10.12, Coup { taille: 7.0, rayon: 8.0, ..FUSIL })] {
            let (m, lueur) = vu(&c, s, true);
            assert!(lueur.is_none() && !m.contains(&Matiere::Eclair) && m.contains(&Matiere::Fumee), "{m:?}");
        }
    }

    #[test]
    fn les_plus_proches_seuls() {
        let mut c = Coups::default();
        let au_loin =
            |k: usize| Coup { de: BREST.offset([k as f32, 0.0]), vers: BREST.offset([k as f32, 9.0]), ..FUSIL };
        c.coups = (0..200).rev().map(au_loin).collect();
        c.trier(10.0, |p| p.distance(BREST));
        assert!(c.coups.len() == COUPS_MAX && c.coups.iter().all(|x| x.de.distance(BREST) < COUPS_MAX as f32));
        c.trier(20.0, |p| p.distance(BREST));
        assert!(c.coups.is_empty());
    }

    #[test]
    fn un_abattu_laisse_une_flaque_au_sol() {
        let c = crate::chargeurs::tests::armes();
        let mut j = Jets::default();
        let tir = TirVue::new(BREST, 0.0, BREST.offset([30.0, 0.0]), true, 0, 0).unwrap();
        let (arme, munition) = (&c.armes()[0], &c.armes()[0].munitions[0]);
        let (bouche, touche) = (Vec3::Z * 1.4, Vec3::Z * 1.1);
        // Un sol qui monte vers l'est.
        let pente = |p: Pos| plat(p) + Vec3::Z * 0.5 * BREST.vector_to(p)[0];
        j.tirer(Tire { tir: &tir, arme, munition, bouche, touche }, 5.0, &pente);
        let f = j.coups.flaques[0];
        assert!(f.ou.distance(tir.vers()) < 1.0 && f.normale.x < -0.3 && f.normale.z > 0.8, "{f:?}");
        assert!(j.coups.coups[0].arrivee > j.coups.coups[0].depart);
        assert_eq!((j.relever(12), j.relever(13)), (0, 12));
    }
}
