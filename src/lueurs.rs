//! Grandes lumières de la nuit (A-11), en vue 3D : les projecteurs allumés d'une base ([`crate::soutien`]) et les fusées
//! des obus éclairants ([`crate::fusees`]). Chacune éclaire le sol sur le rayon que compte le serveur, sans ombre
//! portée, et a son halo. Aucune ne clignote (C-08).

use std::collections::HashMap;

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;

use beta1_common::catalogue::Electrique;
use beta1_common::geo::{Pos, cap_radians};
use beta1_common::protocol::C_EN_SERVICE;

use crate::app::{CameraPrincipale, Extrapolees, GlobeRes, VueRes, sol};
use crate::lumieres::{brume, carres};
use crate::rendu::MatHalo;
use crate::soutien::installations;
use crate::state::{ClientState, StateRes};
use crate::terrain::Terrain;

/// Tête du mât, d'après son modèle (m) : devant le pied, et au-dessus du sol.
pub(crate) const TETE: Vec3 = Vec3::new(0.7, 0.0, 6.6);

/// Sorte de lumière.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Sorte {
    /// À diodes, en haut d'un mât.
    Projecteur,
    /// Au magnésium, sous un parachute.
    Fusee,
}

impl Sorte {
    fn couleur(self) -> [u8; 3] {
        match self {
            Sorte::Projecteur => [255, 246, 226],
            Sorte::Fusee => [255, 226, 176],
        }
    }

    /// Rayon de son halo (m).
    fn halo(self) -> f32 {
        match self {
            Sorte::Projecteur => 2.6,
            Sorte::Fusee => 14.0,
        }
    }
}

/// Une lumière allumée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lueur {
    pub sorte: Sorte,
    /// Numéro de la construction, ou de l'obus.
    pub numero: u32,
    pub pos: Pos,
    /// Sa source, depuis le sol en `pos` (m).
    pub source: Vec3,
    /// Rayon éclairé au sol (m).
    pub rayon: f32,
}

/// Fusées ouvertes, là où elles sont dessinées.
fn fusees<'a>(s: &'a ClientState, ex: &'a Extrapolees) -> impl Iterator<Item = Lueur> + 'a {
    s.munitions.iter().filter_map(move |m| {
        let f = crate::fusees::ouverte(s.catalogue.as_ref(), m)?;
        let hauteur = ex.hauteur(m.numero).unwrap_or(f32::from(m.hauteur) / 10.0);
        Some(Lueur { sorte: Sorte::Fusee, numero: m.numero, pos: m.pos, source: Vec3::Z * hauteur, rayon: f.rayon })
    })
}

/// Lumières posées : celle qui éclaire le sol et le halo de chacune ; le halo que partage chaque sorte.
#[derive(Resource, Default)]
struct Posees {
    lueurs: HashMap<(Sorte, u32), [Entity; 2]>,
    halos: HashMap<Sorte, (Handle<Mesh>, Handle<MatHalo>)>,
}

/// Grandes lumières (jeu seulement).
pub struct LueursPlugin;

impl Plugin for LueursPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Posees>().add_systems(Update, eclairer.in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Hauteur d'où une lumière éclaire le sol sur `rayon` m (m) : prise de haut, elle l'éclaire d'un bord à l'autre, comme
/// le jeu le compte, où que soit sa source.
fn hauteur(rayon: f32) -> f32 {
    rayon / 2.0
}

fn lumiere(l: &Lueur) -> PointLight {
    let ([r, v, b], h) = (l.sorte.couleur(), hauteur(l.rayon));
    PointLight {
        color: Color::srgb_u8(r, v, b),
        intensity: crate::mobilier::flux(h),
        range: h.hypot(l.rayon),
        radius: 0.1,
        ..default()
    }
}

/// L'état reçu, et d'où on le regarde.
type Vues<'w> = (Res<'w, StateRes>, Res<'w, Extrapolees>, Res<'w, VueRes>, Res<'w, GlobeRes>, Res<'w, Terrain>);

/// Allume les lumières que dit le serveur, les suit quand elles descendent ou que l'origine du rendu est recalée
/// (C-01), éteint les autres.
fn eclairer(
    mut commands: Commands,
    mut p: ResMut<Posees>,
    (etat, ex, vue, globe, terrain): Vues,
    fenetres: Query<&Window>,
    cameras: Query<Option<&DistanceFog>, With<CameraPrincipale>>,
    mut places: Query<&mut Transform>,
    (mut meshes, mut mats): (ResMut<Assets<Mesh>>, ResMut<Assets<MatHalo>>),
) {
    let (Some(v), Ok(brouillard)) = (&vue.0, cameras.single()) else { return };
    let visible =
        !globe.actif() && v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= crate::relief::VISIBLE;
    let toutes = projecteurs(&etat.0).chain(fusees(&etat.0, &ex));
    let ici = toutes.filter(|l| visible && l.pos.tile.zone() == v.zone());
    let allumees: HashMap<(Sorte, u32), Lueur> = ici.map(|l| ((l.sorte, l.numero), l)).collect();
    let Posees { lueurs, halos } = &mut *p;
    lueurs.retain(|cle, entites| {
        let garde = allumees.contains_key(cle);
        if !garde {
            entites.iter().for_each(|e| commands.entity(*e).despawn());
        }
        garde
    });
    let (debut, fin) = brume(brouillard);
    for (cle, l) in &allumees {
        let au_sol = sol(v, Some(&*terrain), l.pos);
        let ou = [Vec3::Z * hauteur(l.rayon), l.source].map(|x| Transform::from_translation(au_sol + x));
        if let Some(entites) = lueurs.get(cle) {
            for (e, voulue) in entites.iter().zip(ou) {
                if let Ok(mut place) = places.get_mut(*e) {
                    place.set_if_neq(voulue);
                }
            }
            continue;
        }
        let (mesh, mat) = match halos.get(&l.sorte) {
            Some(h) => h.clone(),
            None => {
                let Some(carre) = carres(&[([0.0; 3], l.sorte.couleur())]) else { continue };
                let h = (meshes.add(carre), mats.add(MatHalo { reglage: Vec4::ZERO }));
                halos.entry(l.sorte).or_insert(h).clone()
            }
        };
        let [haut, source] = ou;
        let halo = (Mesh3d(mesh), MeshMaterial3d(mat), NotShadowCaster, NotShadowReceiver);
        lueurs.insert(*cle, [commands.spawn((lumiere(l), haut)).id(), commands.spawn((halo, source)).id()]);
    }
    // Le brouillard change avec la caméra et la météo.
    for (sorte, (_, mat)) in halos.iter() {
        let reglage = Vec4::new(1.0, sorte.halo(), debut, fin);
        if mats.get(mat).is_some_and(|m| m.reglage != reglage)
            && let Some(mut m) = mats.get_mut(mat)
        {
            m.reglage = reglage;
        }
    }
}

/// Projecteurs allumés : le serveur les dit en service.
pub(crate) fn projecteurs(s: &ClientState) -> impl Iterator<Item = Lueur> + '_ {
    installations(s).filter_map(|i| {
        let Electrique::Eclairage(e) = i.genre else { return None };
        let cap = Quat::from_rotation_z(cap_radians(i.cap));
        (i.drapeaux & C_EN_SERVICE != 0).then(|| Lueur {
            sorte: Sorte::Projecteur,
            numero: i.numero,
            pos: i.pos,
            source: cap * TETE,
            rayon: e.rayon,
        })
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    /// Grandes lumières allumées.
    pub(crate) fn allumees(m: &World) -> usize {
        m.resource::<Posees>().lueurs.len()
    }

    #[test]
    fn elle_eclaire_tout_son_rayon() {
        let pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };
        let l = Lueur { sorte: Sorte::Fusee, numero: 1, pos, source: Vec3::Z * 400.0, rayon: 500.0 };
        let lampe = lumiere(&l);
        // Jusqu'au bord, et pas au-delà ; autant de lumière au pied que sous un projecteur.
        assert!((lampe.range - hauteur(500.0).hypot(500.0)).abs() < 1e-3);
        let pied = |l: &Lueur| lumiere(l).intensity / hauteur(l.rayon).powi(2);
        assert!((pied(&l) / pied(&Lueur { rayon: 80.0, ..l }) - 1.0).abs() < 1e-4);
    }
}
