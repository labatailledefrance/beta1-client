//! Sillage des navires : derrière un navire en marche, une traînée d'écume qui part de
//! la poupe, s'élargit et s'efface, et les deux bras du sillage en V, qui partent de
//! l'étrave à 19,5° de part et d'autre de la route (angle de Kelvin, le même à toute
//! vitesse).
//!
//! Le client garde, par navire, les points de son chemin (un tous les [`PAS`] mètres),
//! datés en temps de jeu ; chaque image, un seul maillage pour tous les sillages est
//! refait, posé sur la mer dessinée, dont il suit la houle. Comme une trace de traceroute :
//! le chemin vient des positions déjà reçues, rien n'est demandé au serveur.

use std::collections::{BTreeMap, VecDeque};

use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use beta1_common::geo::Pos;

use crate::app::{Extrapolees, GlobeRes, VueRes};
use crate::houle::Houle;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Distance entre deux points gardés du chemin (m).
const PAS: f32 = 4.0;
/// Durée de vie de l'écume (s de jeu).
const VIE: f32 = 50.0;
/// Tangente de l'angle de Kelvin (19,47°) : écart d'un bras à la route, par mètre derrière l'étrave.
const KELVIN: f32 = 0.354;
/// Longueur des bras au plus, en longueurs du navire.
const BRAS: f32 = 3.0;
/// Élargissement de la traînée d'écume, en largeurs du navire par minute.
const ETALEMENT: f32 = 1.2;
/// Au-dessus de la mer dessinée (m).
const DESSUS: f32 = 0.15;
/// Largeur d'une maille du sillage (m) sur une mer agitée, dont il suit la surface : celle du relief près de l'œil.
const MAILLE: f32 = 8.0;

/// Un sommet du sillage : position (m, repère du rendu, à plat) et opacité de l'écume.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sommet {
    pub pos: Vec2,
    pub alpha: f32,
}

/// Bandes d'un sillage, en triangles : traînée d'écume derrière la poupe, puis les deux
/// bras du V depuis l'étrave. `chemin` : centres passés du navire, du plus récent au plus
/// ancien, avec leur âge (s) ; `centre` et `avant` : le navire maintenant (avant unitaire) ; `maille` : largeur (m)
/// d'une maille au plus.
pub fn bandes(
    chemin: &[(Vec2, f32)],
    centre: Vec2,
    avant: Vec2,
    [longueur, largeur]: [f32; 2],
    maille: f32,
) -> (Vec<Sommet>, Vec<u32>) {
    // Points de la route, de l'étrave vers l'arrière : (position, distance à l'étrave, âge).
    let mut route: Vec<(Vec2, f32, f32)> =
        vec![(centre + avant * longueur / 2.0, 0.0, 0.0), (centre, longueur / 2.0, 0.0)];
    for &(p, age) in chemin {
        let &(dernier, s, _) = route.last().unwrap_or(&(centre, 0.0, 0.0));
        let d = p.distance(dernier);
        if d > 0.01 && age < VIE {
            route.push((p, s + d, age));
        }
    }
    let mut sommets = Vec::new();
    let mut indices = Vec::new();
    if route.len() < 3 {
        return (sommets, indices);
    }
    // Côté (vers la gauche de la route) en chaque point, d'après ses voisins.
    let cote = |k: usize| {
        let a = route[k.saturating_sub(1)].0;
        let b = route[(k + 1).min(route.len() - 1)].0;
        let d = (a - b).normalize_or(avant);
        Vec2::new(-d.y, d.x)
    };
    let mut bande = |points: Vec<(Vec2, Vec2, f32)>| {
        // Chaque point : bord gauche, bord droit, opacité ; entre eux, autant de mailles sur toute la bande.
        let large = points.iter().map(|(g, d, _)| g.distance(*d)).fold(0.0, f32::max);
        let mailles = (large / maille).ceil().max(1.0) as u32;
        for (k, &(g, d, alpha)) in points.iter().enumerate() {
            let n = sommets.len() as u32;
            sommets.extend((0..=mailles).map(|i| Sommet { pos: g.lerp(d, i as f32 / mailles as f32), alpha }));
            for i in (0..mailles).filter(|_| k > 0) {
                let (b, a) = (n + i, n + i - mailles - 1);
                indices.extend([a, a + 1, b, b, a + 1, b + 1]);
            }
        }
    };
    // Traînée d'écume : de la poupe, de plus en plus large, effacée avec l'âge.
    let poupe = longueur;
    let mut trainee = Vec::new();
    for (k, &(p, s, age)) in route.iter().enumerate() {
        if s < poupe - 0.01 && k + 1 < route.len() && route[k + 1].1 > poupe {
            // La poupe tombe entre ce point et le suivant : un premier bord à la poupe.
            let (q, s2, _) = route[k + 1];
            let x = p + (q - p) * ((poupe - s) / (s2 - s));
            let demi = largeur * 0.45;
            trainee.push((x + cote(k) * demi, x - cote(k) * demi, 0.7));
        } else if s >= poupe {
            let demi = largeur * (0.45 + ETALEMENT * age / 60.0);
            let alpha = 0.7 * (1.0 - age / VIE).powi(2);
            trainee.push((p + cote(k) * demi, p - cote(k) * demi, alpha));
        }
    }
    bande(trainee);
    // Bras du V : à s × tan(19,5°) de la route, minces, effacés avec la distance et l'âge.
    let fin = longueur * BRAS;
    let epaisseur = (largeur * 0.12).max(1.5);
    for signe in [1.0, -1.0] {
        let mut bras = Vec::new();
        for (k, &(p, s, age)) in route.iter().enumerate() {
            if s > fin {
                break;
            }
            let ecart = s * KELVIN + largeur * 0.4 * (s / longueur).min(1.0);
            let alpha = 0.55 * (1.0 - s / fin) * (1.0 - age / VIE);
            let c = cote(k) * signe;
            bras.push((p + c * (ecart + epaisseur / 2.0), p + c * (ecart - epaisseur / 2.0), alpha));
        }
        bande(bras);
    }
    (sommets, indices)
}

/// Chemins gardés et maillage commun.
#[derive(Resource, Default)]
struct Sillages {
    /// Par navire : centres passés (du plus récent au plus ancien) et leur heure (s de jeu).
    chemins: BTreeMap<u32, VecDeque<(Pos, f32)>>,
    rendu: Option<(Entity, Handle<Mesh>)>,
}

/// Sillage des navires.
pub struct SillagePlugin;

impl Plugin for SillagePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Sillages>().add_systems(Update, poser.after(crate::houle::agiter));
    }
}

#[allow(clippy::too_many_arguments)]
fn poser(
    mut commands: Commands,
    state: Res<StateRes>,
    ex: Res<Extrapolees>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    (terrain, houle): (Res<Terrain>, Res<Houle>),
    jeu: Res<crate::state::TempsDuJeu>,
    fenetres: Query<&Window>,
    mut sillages: ResMut<Sillages>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materiaux: ResMut<Assets<StandardMaterial>>,
    mut q: Query<&mut Visibility>,
) {
    let s = &state.0;
    let maintenant = jeu.0;
    let Sillages { chemins, rendu } = &mut *sillages;
    // Chemins : un point de plus quand le navire a avancé d'un pas ; les plus vieux s'en vont.
    chemins.retain(|n, _| s.navires.iter().any(|x| x.numero == *n));
    for n in &s.navires {
        let Some(p) = ex.position(n.numero) else { continue };
        let c = chemins.entry(n.numero).or_default();
        if c.front().is_none_or(|(q, _)| q.distance(p) >= PAS) {
            // Un saut (mise à l'eau, reprise) n'est pas un chemin.
            if c.front().is_some_and(|(q, _)| q.distance(p) > 200.0) {
                c.clear();
            }
            c.push_front((p, maintenant));
        }
        while c.back().is_some_and(|(_, t)| maintenant - t > VIE) {
            c.pop_back();
        }
    }
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    // Sur le relief seulement : de loin, la mer est une carte.
    let visible = !globe.actif() && v.distance(f.height()) <= crate::relief::VISIBLE;
    let (mut positions, mut couleurs, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for n in s.navires.iter().filter(|_| visible) {
        let (Some(p), Some(cap), Some(chemin)) = (ex.position(n.numero), ex.cap(n.numero), chemins.get(&n.numero))
        else {
            continue;
        };
        let t = s.catalogue.as_ref().and_then(|c| c.navires().get(usize::from(n.genre)));
        let coque = t.map_or([20.0, 6.0], |t| [t.longueur, t.largeur]);
        let m = v.monde(p);
        let centre = Vec2::new(m[0], m[1]);
        let z = crate::app::sol(v, Some(&*terrain), p).z + DESSUS;
        let passe: Vec<(Vec2, f32)> = chemin
            .iter()
            .map(|(q, t)| {
                let w = v.monde(*q);
                (Vec2::new(w[0], w[1]), maintenant - t)
            })
            .collect();
        let maille = if houle.agitee() { MAILLE } else { f32::INFINITY };
        let (sommets, idx) = bandes(&passe, centre, Vec2::new(cap.cos(), cap.sin()), coque, maille);
        let base = positions.len() as u32;
        for x in sommets {
            positions.push([x.pos.x, x.pos.y, z + houle.hauteur(x.pos)]);
            couleurs.push([0.93, 0.96, 0.98, x.alpha]);
        }
        indices.extend(idx.into_iter().map(|k| base + k));
    }
    // Rien à dessiner : caché, le maillage gardé tel quel (Bevy refuse un maillage vide).
    if positions.is_empty() {
        if let Some((e, _)) = rendu
            && let Ok(mut vi) = q.get_mut(*e)
            && *vi != Visibility::Hidden
        {
            *vi = Visibility::Hidden;
        }
        return;
    }
    let normales = vec![[0.0, 0.0, 1.0]; positions.len()];
    let maillage = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normales)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, couleurs)
        .with_inserted_indices(Indices::U32(indices));
    match rendu {
        Some((e, mesh)) => {
            let _ = meshes.insert(mesh.id(), maillage);
            if let Ok(mut vi) = q.get_mut(*e)
                && *vi != Visibility::Inherited
            {
                *vi = Visibility::Inherited;
            }
        }
        None => {
            let mesh = meshes.add(maillage);
            let m = materiaux.add(StandardMaterial {
                base_color: Color::WHITE,
                alpha_mode: AlphaMode::Blend,
                perceptual_roughness: 0.8,
                reflectance: 0.2,
                double_sided: true,
                cull_mode: None,
                depth_bias: 4.0,
                ..default()
            });
            let e =
                commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(m), Transform::default(), NotShadowCaster)).id();
            *rendu = Some((e, mesh));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Triangles des sillages montrés.
    pub(crate) fn trace(m: &World) -> usize {
        let Some((e, mesh)) = &m.resource::<Sillages>().rendu else { return 0 };
        let montre = m.get::<Visibility>(*e) != Some(&Visibility::Hidden);
        let mesh = m.resource::<Assets<Mesh>>().get(mesh).filter(|_| montre);
        mesh.and_then(|x| x.indices()).map_or(0, |i| i.len() / 3)
    }

    /// Un navire de 30 m sur 12 qui a filé vers l'est : un point tous les 4 m, 1 s chacun.
    fn sillage(points: usize) -> (Vec<Sommet>, Vec<u32>) {
        let chemin: Vec<(Vec2, f32)> = (1..=points).map(|k| (Vec2::new(-4.0 * k as f32, 0.0), k as f32)).collect();
        bandes(&chemin, Vec2::ZERO, Vec2::X, [30.0, 12.0], f32::INFINITY)
    }

    #[test]
    fn trainee_et_bras_derriere_le_navire() {
        let (s, i) = sillage(40);
        assert!(!s.is_empty() && i.len().is_multiple_of(3));
        assert!(i.iter().all(|&k| (k as usize) < s.len()));
        // Rien devant l'étrave (15 m devant le centre).
        assert!(s.iter().all(|x| x.pos.x <= 15.0 + 1e-3), "{:?}", s.iter().map(|x| x.pos.x).fold(f32::MIN, f32::max));
        // Les bras s'écartent de la route d'environ tan(19,5°) par mètre derrière l'étrave.
        let loin = s.iter().filter(|x| x.pos.x < -60.0).map(|x| x.pos.y.abs()).fold(0.0_f32, f32::max);
        assert!(loin > 25.0, "{loin}");
        // L'écume s'efface vers l'arrière.
        let alpha = |x0: f32| s.iter().filter(|x| (x.pos.x - x0).abs() < 2.1).map(|x| x.alpha).fold(0.0_f32, f32::max);
        assert!(alpha(-20.0) > alpha(-140.0));
    }

    #[test]
    fn rien_sans_chemin() {
        let (s, i) = sillage(0);
        assert!(s.is_empty() && i.is_empty());
        // Trop vieux : oublié.
        let vieux = [(Vec2::new(-10.0, 0.0), VIE + 1.0)];
        let (s, _) = bandes(&vieux, Vec2::ZERO, Vec2::X, [30.0, 12.0], f32::INFINITY);
        assert!(s.is_empty());
    }

    #[test]
    fn sur_une_mer_agitee_les_bandes_ont_plus_de_mailles() {
        let chemin: Vec<(Vec2, f32)> = (1..=40).map(|k| (Vec2::new(-4.0 * k as f32, 0.0), k as f32)).collect();
        let aire = |maille: f32| {
            let (s, i) = bandes(&chemin, Vec2::ZERO, Vec2::X, [30.0, 12.0], maille);
            let t = |t: &[u32; 3]| {
                let [a, b, c] = t.map(|k| s[k as usize].pos);
                (b - a).perp_dot(c - a).abs() / 2.0
            };
            (i.len(), i.as_chunks::<3>().0.iter().map(t).sum::<f32>())
        };
        let ((peu, plate), (plus, agitee)) = (aire(f32::INFINITY), aire(4.0));
        assert!(plus > 2 * peu, "{plus} {peu}");
        assert!((agitee / plate - 1.0).abs() < 0.01, "la même surface : {agitee} {plate}");
    }
}
