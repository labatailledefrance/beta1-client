//! Le mât des lieux à occuper (LOCATIONS) : un grand mât rayé, planté sur leur bâtiment, ou à leur place quand ils n'en
//! ont pas. Il dit de loin qu'il y a là quelque chose à tenir, et son pavillon si c'est fait : déployé en haut du mât quand
//! le lieu est tenu, en lambeaux à mi-hauteur sinon. La forme et la hauteur le disent, pas la seule couleur (C-08).
//!
//! Affichage seul : la garnison vient du serveur ([`crate::garnisons`]), la mairie reprise aussi, par sa commune.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};
use std::time::Duration;

use beta1_common::geo::Pos;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::time::common_conditions::on_timer;

use crate::app::{GlobeRes, VueRes};
use crate::carte_lieux::{ATenir, CarteLieux};
use crate::relief::{self, Maillage, lineaire};
use crate::rendu::{MATIERE_PEINTE, MATIERE_TOILE, MatModele, mat_modele};
use crate::state::{ClientState, StateRes};
use crate::terrain::{Debout, Terrain, mesh};

/// Jusqu'où du point visé les mâts se dressent (m) : au-delà, un pavillon ne fait plus que quelques pixels.
const PORTEE: f32 = 2_500.0;
/// Écart entre deux vérifications de ce qui est dressé.
const PERIODE: Duration = Duration::from_millis(500);
/// Hauteur du mât au-dessus du toit, et ce qui s'en enfonce dans le bâtiment (m) : un toit en pente ne le déchausse pas.
const HAUTEUR: f32 = 16.0;
const ENFONCE: f32 = 6.0;
/// Hauteur d'une bande du mât (m).
const BANDE: f32 = 2.0;
/// Rayon du mât au pied et en tête (m).
const RAYONS: [f32; 2] = [0.16, 0.08];
/// Pavillon : battant et guindant (m).
const PAVILLON: [f32; 2] = [4.8, 3.2];
/// Part de la taille d'un mât que prend celui d'une mairie, souvent à peine plus grande qu'une maison.
const MAIRIE: f32 = 0.65;
/// Côtés d'un tube, carreaux d'un pavillon.
const COTES: usize = 12;
const CARREAUX: [usize; 2] = [18, 8];

/// Ce que dit un mât.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Etat {
    /// Tenu : le pavillon est en haut, déployé.
    Tenu,
    /// À reprendre : un lambeau pend à mi-hauteur.
    Perdu,
    /// Le serveur n'en a encore rien dit : le mât est nu.
    Inconnu,
}

/// Un mât dressé.
struct Dresse {
    mat: Entity,
    pavillon: Entity,
    etat: Etat,
    /// Le bâtiment qui le porte ; `None` : il est au sol.
    porteur: Option<Debout>,
    pied: Pos,
    altitude: f32,
    taille: f32,
}

/// Maillages et matériaux communs à tous.
struct Modeles {
    mat: Handle<Mesh>,
    deploye: Handle<Mesh>,
    lambeau: Handle<Mesh>,
    peinture: Handle<MatModele>,
    toile: Handle<MatModele>,
}

impl Modeles {
    fn new(meshes: &mut Assets<Mesh>, mats: &mut Assets<MatModele>) -> Modeles {
        let base = StandardMaterial {
            perceptual_roughness: 0.85,
            reflectance: 0.2,
            double_sided: true,
            cull_mode: None,
            ..default()
        };
        Modeles {
            mat: meshes.add(mesh(mat())),
            deploye: meshes.add(mesh(deploye())),
            lambeau: meshes.add(mesh(lambeau())),
            peinture: mats.add(mat_modele(base.clone(), MATIERE_PEINTE)),
            toile: mats.add(mat_modele(base, MATIERE_TOILE)),
        }
    }

    /// Le pavillon d'un mât dans cet état ; `None` : il n'en a pas.
    fn pavillon(&self, e: Etat) -> Option<&Handle<Mesh>> {
        match e {
            Etat::Tenu => Some(&self.deploye),
            Etat::Perdu => Some(&self.lambeau),
            Etat::Inconnu => None,
        }
    }
}

/// Mâts dressés, par rang de leur lieu.
#[derive(Resource, Default)]
pub(crate) struct Pavillons {
    modeles: Option<Modeles>,
    dresses: BTreeMap<usize, Dresse>,
}

#[cfg(test)]
impl Pavillons {
    /// Combien de mâts sont dressés.
    pub(crate) fn nombre(&self) -> usize {
        self.dresses.len()
    }
}

/// Mâts et pavillons des lieux à occuper.
pub struct PavillonsPlugin;

impl Plugin for PavillonsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Pavillons>().add_systems(
            Update,
            (dresser.run_if(on_timer(PERIODE)), placer).chain().in_set(crate::etapes::EtapeImage::Scene),
        );
    }
}

/// Ce que dit le mât du lieu `l` : sa garnison, ou l'état de sa commune pour une mairie.
fn etat(l: &ATenir, s: &ClientState, terrain: &Terrain) -> Etat {
    let reprise = || Some(s.communes.get(&terrain.commune(l.pos)??)?.mairie);
    match l.tenu.or_else(|| if l.mairie { reprise() } else { None }) {
        Some(true) => Etat::Tenu,
        Some(false) => Etat::Perdu,
        None => Etat::Inconnu,
    }
}

/// Dresse les mâts des lieux à portée dont la tile est chargée, change le pavillon de ceux qu'on prend ou qu'on perd, et
/// retire les autres. Un bâtiment qui s'effondre laisse le sien au sol.
fn dresser(
    mut commands: Commands,
    mut pavillons: ResMut<Pavillons>,
    (state, vue, terrain, lieux): (Res<StateRes>, Res<VueRes>, Res<Terrain>, Res<CarteLieux>),
    (mut meshes, mut mats): (ResMut<Assets<Mesh>>, ResMut<Assets<MatModele>>),
) {
    let (Some(a), Some(v)) = (&state.0.affichage, &vue.0) else { return };
    let Pavillons { modeles, dresses } = &mut *pavillons;
    let modeles = modeles.get_or_insert_with(|| Modeles::new(&mut meshes, &mut mats));
    let mut anciens = std::mem::take(dresses);
    for l in lieux.a_tenir(&state.0, v.centre, PORTEE) {
        let (ancien, porteur) = (anciens.remove(&l.rang), terrain.batiment_du_lieu(l.pos));
        // Chercher où planter un mât demande d'étudier tout le bâtiment : une fois tant qu'il ne change pas.
        let meme = ancien.as_ref().filter(|d| porteur.is_some() && d.porteur == porteur);
        let pied = meme.map(|d| (d.pied, d.altitude)).or_else(|| terrain.pied_du_mat(l.pos, porteur.as_ref(), a));
        let Some((pied, altitude)) = pied else {
            anciens.extend(ancien.map(|d| (l.rang, d)));
            continue;
        };
        let (etat, taille) = (etat(&l, &state.0, &terrain), if l.mairie { MAIRIE } else { 1.0 });
        let d = match ancien {
            Some(d) => {
                if d.etat != etat {
                    hisser(&mut commands, d.pavillon, modeles, etat);
                }
                Dresse { etat, porteur, pied, altitude, taille, ..d }
            }
            None => {
                let mat = commands.spawn((Transform::default(), Visibility::Hidden)).id();
                commands.spawn((Mesh3d(modeles.mat.clone()), MeshMaterial3d(modeles.peinture.clone()), ChildOf(mat)));
                let pavillon = commands.spawn((Transform::default(), Visibility::Inherited, ChildOf(mat))).id();
                hisser(&mut commands, pavillon, modeles, etat);
                Dresse { mat, pavillon, etat, porteur, pied, altitude, taille }
            }
        };
        dresses.insert(l.rang, d);
    }
    for d in anciens.into_values() {
        commands.entity(d.mat).despawn();
    }
}

/// Change le pavillon d'un mât.
fn hisser(commands: &mut Commands, pavillon: Entity, modeles: &Modeles, etat: Etat) {
    let mut e = commands.entity(pavillon);
    match modeles.pavillon(etat) {
        Some(m) => e.insert((Mesh3d(m.clone()), MeshMaterial3d(modeles.toile.clone()), NotShadowCaster)),
        None => e.remove::<Mesh3d>(),
    };
}

/// Suit l'origine du rendu (C-01) et le vent ; cache les mâts quand la carte ou le globe remplace le relief.
fn placer(
    pavillons: Res<Pavillons>,
    (state, vue, globe, temps): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Time>),
    fenetres: Query<&Window>,
    mut places: Query<(&mut Transform, &mut Visibility)>,
) {
    let Some(v) = &vue.0 else { return };
    let visible = !globe.actif() && v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= relief::VISIBLE;
    let voulue = if visible { Visibility::Inherited } else { Visibility::Hidden };
    let sens = sens_du_vent(state.0.meteo.vent_ms());
    for (rang, d) in &pavillons.dresses {
        if let Ok((mut t, mut vis)) = places.get_mut(d.mat) {
            let c = v.monde(d.pied);
            t.set_if_neq(Transform::from_xyz(c[0], c[1], d.altitude).with_scale(Vec3::splat(d.taille)));
            vis.set_if_neq(voulue);
        }
        if visible && let Ok((mut t, _)) = places.get_mut(d.pavillon) {
            let angle = sens + balancement(temps.elapsed_secs_wrapped(), *rang);
            t.set_if_neq(Transform::from_rotation(Quat::from_rotation_z(angle)));
        }
    }
}

/// Angle (rad, depuis l'est) vers où le vent porte un pavillon ; sans vent, vers l'est.
fn sens_du_vent([est, nord]: [f32; 2]) -> f32 {
    if est.hypot(nord) < 0.1 { 0.0 } else { nord.atan2(est) }
}

/// De combien un pavillon s'écarte du lit du vent à l'instant `t` (s), chacun à son heure.
fn balancement(t: f32, rang: usize) -> f32 {
    let phase = rang as f32 * 1.7;
    0.10 * (t * 1.3 + phase).sin() + 0.05 * (t * 3.1 + 2.0 * phase).sin()
}

/// Couleur sRGB, rendue linéaire.
fn teinte(c: [u8; 3]) -> [f32; 4] {
    [lineaire(c[0]), lineaire(c[1]), lineaire(c[2]), 1.0]
}

/// Une nappe lisse de `n` × `m` carreaux : sa surface `f` et sa couleur, à (u, v) dans [0, 1]². Ses normales sont celles
/// de la surface, prises entre deux points voisins.
fn nappe(o: &mut Maillage, [n, m]: [usize; 2], f: impl Fn(f32, f32) -> Vec3, couleur: impl Fn(f32, f32) -> [f32; 4]) {
    const PAS: f32 = 1e-3;
    let base = o.positions.len() as u32;
    for j in 0..=m {
        for i in 0..=n {
            let (u, v) = (i as f32 / n as f32, j as f32 / m as f32);
            let du = f(u + PAS, v) - f(u - PAS, v);
            let dv = f(u, v + PAS) - f(u, v - PAS);
            o.positions.push(f(u, v).to_array());
            o.normales.push(du.cross(dv).try_normalize().unwrap_or(Vec3::Z).to_array());
            o.couleurs.push(couleur(u, v));
        }
    }
    let rang = n as u32 + 1;
    for j in 0..m as u32 {
        for i in 0..n as u32 {
            let a = base + j * rang + i;
            o.indices.extend([a, a + 1, a + rang + 1, a, a + rang + 1, a + rang]);
        }
    }
}

/// Le mât, à bandes rouges et blanches, sa pomme dorée en tête et la drisse le long ; son pied est à l'origine.
fn mat() -> Maillage {
    let mut o = Maillage::default();
    let (rouge, blanc) = (teinte([150, 42, 36]), teinte([206, 201, 188]));
    let bandes = ((HAUTEUR + ENFONCE) / BANDE).round() as usize;
    let rayon = |z: f32| RAYONS[0] + (RAYONS[1] - RAYONS[0]) * (z / HAUTEUR).clamp(0.0, 1.0);
    for k in 0..bandes {
        let bas = k as f32 * BANDE - ENFONCE;
        let surface = |u: f32, v: f32| {
            let (z, a) = (bas + v * BANDE, u * TAU);
            Vec3::new(a.cos() * rayon(z), a.sin() * rayon(z), z)
        };
        // Comptées depuis la tête : la dernière est rouge.
        let c = if (bandes - k) % 2 == 1 { rouge } else { blanc };
        nappe(&mut o, [COTES, 1], surface, |_, _| c);
    }
    let or = teinte([168, 132, 58]);
    let pomme = |u: f32, v: f32| {
        let (a, b) = (u * TAU, (v - 0.5) * PI);
        Vec3::new(a.cos() * b.cos(), a.sin() * b.cos(), b.sin()) * 0.22 + Vec3::Z * (HAUTEUR + 0.15)
    };
    nappe(&mut o, [COTES, 8], pomme, |_, _| or);
    let drisse = |u: f32, v: f32| {
        let a = u * TAU;
        Vec3::new(0.24 + 0.015 * a.cos(), 0.015 * a.sin(), 1.2 + v * (HAUTEUR - 1.3))
    };
    let corde = teinte([120, 112, 96]);
    nappe(&mut o, [5, 1], drisse, |_, _| corde);
    o
}

/// Les trois bandes du pavillon, de la hampe au battant.
fn tricolore(u: f32, [bleu, blanc, rouge]: [[u8; 3]; 3]) -> [f32; 4] {
    teinte(if u < 1.0 / 3.0 {
        bleu
    } else if u < 2.0 / 3.0 {
        blanc
    } else {
        rouge
    })
}

/// Pavillon déployé en haut du mât : il ondule de plus en plus vers son battant.
fn deploye() -> Maillage {
    let mut o = Maillage::default();
    let [battant, guindant] = PAVILLON;
    let surface = |u: f32, v: f32| {
        let onde = (u * 2.6 * PI - v * 0.9).sin() * 0.34 * u.max(0.0).sqrt();
        Vec3::new(0.2 + u * battant * 0.96, onde, HAUTEUR - 0.25 - guindant * (1.0 - v) - 0.35 * u * u)
    };
    // Trois nappes : la limite de deux couleurs reste nette.
    for k in 0..3 {
        let part = |u: f32| (k as f32 + u) / 3.0;
        let c = tricolore((k as f32 + 0.5) / 3.0, [[30, 48, 104], [222, 218, 206], [172, 40, 44]]);
        nappe(&mut o, [CARREAUX[0] / 3, CARREAUX[1]], |u, v| surface(part(u), v), |_, _| c);
    }
    o
}

/// Lambeau d'un pavillon en berne : délavé, court, déchiré, il pend le long du mât.
fn lambeau() -> Maillage {
    let mut o = Maillage::default();
    let haut = HAUTEUR * 0.56;
    // Longueur qui reste à chaque hauteur, du bas (0) au haut (1).
    let reste = |v: f32| 0.62 + 0.2 * (v * 11.0).sin() + 0.16 * (v * 23.0 + 1.0).sin();
    let surface = |u: f32, v: f32| {
        let long = u * reste(v);
        let pli = (long * 7.0 + v * 1.5).sin() * 0.16 * long.max(0.0).sqrt();
        Vec3::new(0.2 + 1.15 * (long * 1.3).sin(), pli, haut - 2.4 * (1.0 - v) - 2.1 * long * long)
    };
    for k in 0..3 {
        let part = |u: f32| (k as f32 + u) / 3.0;
        let c = tricolore((k as f32 + 0.5) / 3.0, [[88, 94, 108], [158, 152, 138], [124, 88, 80]]);
        nappe(&mut o, [CARREAUX[0] / 3, 2 * CARREAUX[1]], |u, v| surface(part(u), v), |_, _| c);
    }
    o
}

#[cfg(test)]
mod tests {
    use beta1_common::geo::TileId;

    use super::*;

    const ICI: Pos = Pos { tile: TileId { ix: 147, iy: 6829 }, local: [0.0, 0.0] };

    fn hauteurs(m: &Maillage) -> [f32; 2] {
        m.positions.iter().fold([f32::MAX, f32::MIN], |h, p| [h[0].min(p[2]), h[1].max(p[2])])
    }

    #[test]
    fn maillages_sains_et_legers() {
        for (nom, m) in [("mât", mat()), ("déployé", deploye()), ("lambeau", lambeau())] {
            assert!(m.indices.len() / 3 < 1_500, "{nom} : {} triangles", m.indices.len() / 3);
            assert!((m.normales.len(), m.couleurs.len()) == (m.positions.len(), m.positions.len()), "{nom}");
            assert!(m.indices.iter().all(|i| (*i as usize) < m.positions.len()), "{nom}");
            for (p, n) in m.positions.iter().zip(&m.normales) {
                assert!(p.iter().all(|x| x.is_finite() && x.abs() < 30.0), "{nom} : {p:?}");
                assert!((Vec3::from(*n).length() - 1.0).abs() < 1e-3, "{nom} : normale {n:?}");
            }
        }
        // Les normales du mât regardent dehors.
        let m = mat();
        let dehors = |(p, n): (&[f32; 3], &[f32; 3])| p[0] * n[0] + p[1] * n[1] > 0.0;
        assert!(m.positions.iter().zip(&m.normales).take(2 * (COTES + 1)).all(dehors));
    }

    /// Tenu ou non se voit à la hauteur et à la taille du pavillon, même sans les couleurs (C-08).
    #[test]
    fn un_lieu_perdu_se_lit_sans_les_couleurs() {
        let (haut, bas) = (hauteurs(&deploye()), hauteurs(&lambeau()));
        assert!(haut[1] > HAUTEUR - 0.5 && bas[1] < 0.6 * HAUTEUR, "{haut:?} {bas:?}");
        assert!(bas[1] < haut[0] && bas[0] > 1.5, "aucun ne touche le toit : {haut:?} {bas:?}");
        let large = |m: &Maillage| m.positions.iter().map(|p| p[0]).fold(0.0, f32::max);
        assert!(large(&deploye()) > 2.5 * large(&lambeau()));
        let mat = hauteurs(&mat());
        assert!((mat[0] + ENFONCE).abs() < 1e-3 && (HAUTEUR..HAUTEUR + 0.5).contains(&mat[1]), "{mat:?}");
    }

    #[test]
    fn ce_que_dit_le_mat() {
        let (s, terrain) = (ClientState::default(), Terrain::default());
        let lieu = |mairie, tenu| ATenir { rang: 0, pos: ICI, mairie, tenu };
        let vu = |mairie, tenu| etat(&lieu(mairie, tenu), &s, &terrain);
        assert_eq!((vu(false, Some(true)), vu(false, Some(false))), (Etat::Tenu, Etat::Perdu));
        assert_eq!(vu(true, Some(true)), Etat::Tenu, "outre-mer, tenue d'office");
        assert_eq!((vu(false, None), vu(true, None)), (Etat::Inconnu, Etat::Inconnu), "le serveur n'a rien dit");
    }

    #[test]
    fn le_pavillon_suit_le_vent() {
        assert_eq!(sens_du_vent([0.0, 0.0]), 0.0);
        assert!((sens_du_vent([0.0, 5.0]) - PI / 2.0).abs() < 1e-6, "il porte vers le nord");
        assert!((0..400).all(|k| balancement(k as f32 * 0.1, k).abs() <= 0.15));
    }
}
