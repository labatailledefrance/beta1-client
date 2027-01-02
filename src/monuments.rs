//! Monuments (B-02, E-01) : un modèle fidèle à la place des bâtiments que le client bâtirait depuis la BD TOPO. Le mod dit
//! lequel, où, et quels bâtiments il habille : ceux-là ne se dessinent plus ([`crate::batiments::Bati::avec_monuments`]).
//!
//! Affichage seul : au serveur, ce sont des bâtiments comme les autres. Quand le principal s'effondre, le monument tombe
//! avec lui, et les gravats de ses bâtiments paraissent à sa place.
//!
//! Comme un grand ouvrage, un monument ne dépend d'aucune tile : la tour Eiffel se voit avant que le relief à son pied ne
//! soit chargé.

use std::collections::BTreeMap;

use beta1_common::affichage::monuments::Monument;
use beta1_common::geo::Pos;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;

use crate::app::{CameraPrincipale, GlobeRes, StateRes, VueRes};
use crate::grands_ouvrages::lieu;
use crate::relief;
use crate::terrain::{MontrerMonuments, Terrain};
use crate::vehicules::VehiculesRes;

/// Distance (m) de l'œil en deçà de laquelle le modèle fin se montre.
const PRES: f32 = 1500.0;
/// Marge avant de changer de niveau, ou de ne plus garder un monument (part de la distance).
const MARGES: (f32, f32) = (1.12, 1.5);
/// Accélération de la chute (m/s²) : le sommet arrive au sol comme un corps qui tombe.
const PESANTEUR: f32 = 9.81;

/// Un monument posé.
struct Pose {
    entite: Entity,
    /// Niveau de détail montré.
    niveau: usize,
    /// Hauteur du modèle (m).
    hauteur: f32,
}

/// Monuments posés, par rang dans l'affichage dont ils viennent.
#[derive(Resource, Default)]
struct Poses {
    /// Monuments de l'affichage : un autre serveur en a d'autres.
    source: Vec<Monument>,
    /// Ceux que l'éditeur montre à leur place.
    demandes: Option<Vec<Monument>>,
    entites: BTreeMap<usize, Pose>,
    /// Ceux dont le bâtiment principal est effondré : depuis combien de temps on les voit tomber (s) ; l'infini, ils
    /// étaient à terre avant qu'on les voie.
    tombes: BTreeMap<usize, f32>,
}

impl Poses {
    /// Prend les monuments `voulus`. Déplacé ou tourné, un monument reste posé ; une autre liste ou un autre modèle, et tous
    /// sont à refaire : rend les entités de ceux d'avant.
    fn prendre(&mut self, voulus: Vec<Monument>) -> Vec<Entity> {
        let memes = self.source.len() == voulus.len()
            && self.source.iter().zip(&voulus).all(|(a, b)| (&a.id, &a.modele) == (&b.id, &b.modele));
        self.source = voulus;
        if memes {
            return Vec::new();
        }
        self.tombes.clear();
        std::mem::take(&mut self.entites).into_values().map(|p| p.entite).collect()
    }
}

/// Monuments à l'écran.
pub struct MonumentsPlugin;

impl Plugin for MonumentsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Poses>()
            .add_systems(Update, (retenir, poser).chain().in_set(crate::etapes::EtapeImage::Scene));
    }
}

/// Retient les monuments que l'éditeur demande de montrer.
fn retenir(mut lus: MessageReader<MontrerMonuments>, mut poses: ResMut<Poses>) {
    if let Some(MontrerMonuments(v)) = lus.read().last() {
        poses.demandes = Some(v.clone());
    }
}

/// Niveau de détail à `distance` m de l'œil, sachant celui qu'il montre.
fn niveau(distance: f32, montre: Option<usize>) -> usize {
    let limite = crate::options::part_des_modeles() * if montre == Some(0) { PRES * MARGES.0 } else { PRES };
    usize::from(distance > limite)
}

/// Jusqu'où il se voit (m).
fn portee(m: &Monument) -> f32 {
    if m.loin { relief::horizon() } else { relief::niveaux()[usize::from(crate::options::niveau_batiments())] }
}

/// Part de sa hauteur encore debout `depuis` secondes après l'effondrement ; `None` : il est à terre.
fn debout(depuis: f32, hauteur: f32) -> Option<f32> {
    let reste = 1.0 - PESANTEUR * depuis * depuis / (2.0 * hauteur.max(1.0));
    (reste > 0.0).then_some(reste)
}

/// Note ceux dont le bâtiment principal s'est effondré, ou est de nouveau debout : une partie neuve. Sa tile n'est pas
/// chargée : on garde ce qu'on en savait.
fn suivre(poses: &mut Poses, terrain: &Terrain, ecoule: f32) {
    for t in poses.tombes.values_mut() {
        *t += ecoule;
    }
    for (k, m) in poses.source.iter().enumerate() {
        let Some((pos, id)) = lieu(m.zone, [m.position[0], m.position[1]]).zip(m.principal()) else { continue };
        match terrain.monument_effondre(pos.tile, id) {
            Some(true) => {
                let vu = poses.entites.contains_key(&k);
                poses.tombes.entry(k).or_insert(if vu { 0.0 } else { f32::INFINITY });
            }
            Some(false) => {
                poses.tombes.remove(&k);
            }
            None => {}
        }
    }
}

/// Pose les monuments à portée, au niveau de détail de leur distance ; les suit quand l'origine du rendu est recalée
/// (C-01) ; les cache quand la carte ou le globe remplace le relief, et une fois à terre ; les rend au loin.
fn poser(
    mut commands: Commands,
    mut poses: ResMut<Poses>,
    (etat, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    (vehicules, temps): (Res<VehiculesRes>, Res<Time>),
    fenetres: Query<&Window>,
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut places: Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
) {
    let (Some(a), Some(v), Ok(camera)) = (&etat.0.affichage, &vue.0, cameras.single()) else { return };
    let poses = &mut *poses;
    let voulus = poses.demandes.as_deref().unwrap_or(a.monuments());
    if poses.source != voulus {
        let voulus = voulus.to_vec();
        for e in poses.prendre(voulus) {
            commands.entity(e).despawn();
        }
    }
    suivre(poses, &terrain, temps.delta_secs());
    let visible = !globe.actif() && v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= relief::VISIBLE;
    for (k, m) in poses.source.iter().enumerate() {
        let Some(pos) = lieu(m.zone, [m.position[0], m.position[1]]) else { continue };
        let montre = poses.entites.get(&k).map(|p| p.niveau);
        let marge = if montre.is_some() { MARGES.1 } else { 1.0 };
        if v.centre.distance(pos) > portee(m) * marge {
            if let Some(p) = poses.entites.remove(&k) {
                commands.entity(p.entite).despawn();
            }
            continue;
        }
        let place = placer(m, pos, v);
        let depuis = poses.tombes.get(&k).copied();
        let voulu = niveau(camera.translation.distance(place.translation), montre);
        // Le nouveau niveau remplace l'ancien dans la même image ; sur la carte, il attend.
        if visible
            && montre != Some(voulu)
            && let Some(p) = dresser(&mut commands, &vehicules, m, voulu)
        {
            commands.entity(p.entite).insert(tenir(place, depuis, p.hauteur, visible));
            if let Some(ancien) = poses.entites.insert(k, p) {
                commands.entity(ancien.entite).despawn();
            }
            continue;
        }
        let Some(p) = poses.entites.get(&k) else { continue };
        let Ok((mut t, mut vis)) = places.get_mut(p.entite) else { continue };
        let (place, voit) = tenir(place, depuis, p.hauteur, visible);
        t.set_if_neq(place);
        vis.set_if_neq(voit);
    }
}

/// Place et visibilité d'un monument de `hauteur` m dont le bâtiment principal est tombé `depuis` tant de secondes
/// (`None` : il est debout), quand le relief est `visible`.
fn tenir(place: Transform, depuis: Option<f32>, hauteur: f32, visible: bool) -> (Transform, Visibility) {
    let reste = depuis.map_or(Some(1.0), |s| debout(s, hauteur));
    let voit = if visible && reste.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    (place.with_scale(Vec3::new(1.0, 1.0, reste.unwrap_or(1.0))), voit)
}

/// Place d'un monument dans le repère du rendu, debout.
fn placer(m: &Monument, pos: Pos, v: &crate::vue::Vue) -> Transform {
    let c = v.monde(pos);
    let cap = f32::from(m.cap) / 10.0;
    Transform::from_xyz(c[0], c[1], m.position[2] as f32 / 100.0)
        .with_rotation(Quat::from_rotation_z((90.0 - cap).to_radians()))
}

/// Dresse le monument au niveau de détail `niveau`, sans le placer ; `None` : son modèle n'est pas encore là, il est
/// demandé. De loin, il ne porte pas d'ombre.
fn dresser(commands: &mut Commands, vehicules: &VehiculesRes, m: &Monument, niveau: usize) -> Option<Pose> {
    let (maillages, boite) = vehicules.a_modele(&m.modele).then(|| vehicules.niveau(&m.modele, niveau))??;
    let entite = commands.spawn_empty().id();
    for (maillage, materiau, place) in maillages {
        let mut e = commands.spawn((Mesh3d(maillage), MeshMaterial3d(materiau), place, ChildOf(entite)));
        if niveau > 0 {
            e.insert(NotShadowCaster);
        }
    }
    Some(Pose { entite, niveau, hauteur: boite[1].z })
}

#[cfg(test)]
mod tests {
    use beta1_common::affichage::{Affichage, Contenu};

    use super::*;

    /// Un monument de la tile (147, 6838).
    fn monument() -> Monument {
        Monument {
            id: "essai".into(),
            modele: "tour-eiffel".into(),
            batiments: vec![7, 3],
            zone: 0,
            position: [14_751_000, 683_850_600, 3_350],
            cap: 3_150,
            loin: true,
        }
    }

    #[test]
    fn place_dans_la_projection() {
        let m = monument();
        assert!(m.valide());
        let pos = lieu(m.zone, [m.position[0], m.position[1]]).unwrap();
        assert_eq!((pos.tile.ix, pos.tile.iy, pos.local), (147, 6838, [10.0, 6.0]));
        let v = crate::vue::Vue::new(pos);
        let t = placer(&m, pos, &v);
        assert!((t.translation - Vec3::new(10.0, 6.0, 33.5)).length() < 1e-3, "{t:?}");
        // Cap 315 : le devant regarde le nord-ouest ; la gauche, le sud-ouest.
        let d = std::f32::consts::FRAC_1_SQRT_2;
        assert!((t.rotation * Vec3::X - Vec3::new(-d, d, 0.0)).length() < 1e-3);
        assert!((t.rotation * Vec3::Y - Vec3::new(-d, -d, 0.0)).length() < 1e-3);
    }

    #[test]
    fn niveau_de_detail_et_portee() {
        assert_eq!((niveau(1000.0, None), niveau(1600.0, None)), (0, 1));
        assert_eq!((niveau(1600.0, Some(0)), niveau(1700.0, Some(0)), niveau(1600.0, Some(1))), (0, 1, 1));
        let m = monument();
        assert_eq!(portee(&m), relief::horizon());
        assert!(portee(&Monument { loin: false, ..m }) < relief::horizon());
    }

    #[test]
    fn la_chute_dure_celle_d_un_corps() {
        assert_eq!(debout(0.0, 330.0), Some(1.0));
        let mi = debout(4.0, 330.0).unwrap();
        assert!((0.7..0.8).contains(&mi), "{mi}");
        assert!(debout(8.0, 330.0).is_some() && debout(8.3, 330.0).is_none());
        assert!(debout(3.0, 40.0).is_none());
        let (t, voit) = tenir(Transform::IDENTITY, Some(4.0), 330.0, true);
        assert_eq!((t.scale, voit), (Vec3::new(1.0, 1.0, mi), Visibility::Inherited));
        assert_eq!(tenir(Transform::IDENTITY, Some(f32::INFINITY), 330.0, true).1, Visibility::Hidden);
        assert_eq!(tenir(Transform::IDENTITY, None, 330.0, false), (Transform::IDENTITY, Visibility::Hidden));
    }

    /// Posé une fois son modèle prêt ; caché sur la carte ; rendu au loin ; un autre serveur en a d'autres.
    #[test]
    fn pose_suivi_et_rendu() {
        let mut a = App::new();
        a.init_resource::<Time>().init_resource::<GlobeRes>().init_resource::<Terrain>();
        a.init_resource::<Poses>().init_resource::<StateRes>().init_resource::<VehiculesRes>();
        let m = monument();
        let pos = lieu(m.zone, [m.position[0], m.position[1]]).unwrap();
        a.insert_resource(VueRes(Some(crate::vue::Vue::new(pos))));
        a.world_mut().spawn((CameraPrincipale, Transform::from_xyz(0.0, -300.0, 200.0)));
        let contenu = |monuments| Contenu { monuments, ..crate::batiments::tests::contenu(Vec::new()) };
        let affichage = |v| Some(Affichage::new(contenu(v)).unwrap_or_else(|_| panic!()));
        a.world_mut().resource_mut::<StateRes>().0.affichage = affichage(vec![m.clone()]);
        a.add_systems(Update, poser);
        a.update();
        assert!(a.world().resource::<Poses>().entites.is_empty(), "son modèle n'est pas là");
        assert_eq!(a.world().resource::<VehiculesRes>().a_demander(), ["tour-eiffel"]);

        a.world_mut().resource_mut::<VehiculesRes>().preter("tour-eiffel", 330.0);
        let montres = |a: &mut App| {
            a.update();
            let poses = a.world().resource::<Poses>();
            let v: Vec<_> = poses.entites.values().map(|p| (p.entite, p.niveau, p.hauteur)).collect();
            let vis = |e| *a.world().get::<Visibility>(e).unwrap() != Visibility::Hidden;
            v.into_iter().map(|(e, n, h)| (n, h, vis(e))).collect::<Vec<_>>()
        };
        assert_eq!(montres(&mut a), [(0, 330.0, true)]);
        // De loin, le modèle léger remplace l'autre : une seule entité par sous-maillage.
        let mut camera = a.world_mut().query_filtered::<&mut Transform, With<CameraPrincipale>>();
        camera.single_mut(a.world_mut()).unwrap().translation.y = -3000.0;
        assert_eq!(montres(&mut a), [(1, 330.0, true)]);
        assert_eq!(a.world_mut().query::<&Mesh3d>().iter(a.world()).count(), 1);
        // Effondré, il tombe, puis disparaît ; vu pour la première fois, il était déjà à terre.
        a.world_mut().resource_mut::<Poses>().tombes.insert(0, 4.0);
        assert_eq!(montres(&mut a), [(1, 330.0, true)]);
        a.world_mut().resource_mut::<Poses>().tombes.insert(0, 60.0);
        assert_eq!(montres(&mut a), [(1, 330.0, false)]);
        a.world_mut().resource_mut::<Poses>().tombes.clear();
        // La carte le cache ; au loin, il est rendu.
        a.world_mut().resource_mut::<VueRes>().0.as_mut().unwrap().echelle = 100.0;
        assert_eq!(montres(&mut a), [(1, 330.0, false)]);
        a.world_mut().resource_mut::<VueRes>().0.as_mut().unwrap().centre = pos.offset([40_000.0, 0.0]);
        assert!(montres(&mut a).is_empty());
        assert_eq!(a.world_mut().query::<&Mesh3d>().iter(a.world()).count(), 0);
        // L'éditeur le déplace : le même, ailleurs. Il en change le modèle : un autre, dont on attend le fichier.
        let debout = a.world().resource::<Poses>().source[0].clone();
        a.world_mut().resource_mut::<VueRes>().0 = Some(crate::vue::Vue::new(pos));
        assert_eq!(montres(&mut a), [(1, 330.0, true)]);
        let entite = |a: &App| a.world().resource::<Poses>().entites.values().map(|p| p.entite).next();
        let avant = entite(&a);
        let deplace = Monument { position: [14_752_000, 683_850_600, 3_350], ..debout };
        a.world_mut().resource_mut::<Poses>().demandes = Some(vec![deplace.clone()]);
        assert_eq!(montres(&mut a), [(1, 330.0, true)]);
        assert_eq!(entite(&a), avant);
        // Dix mètres plus à l'est que les dix d'avant.
        assert_eq!(a.world().get::<Transform>(avant.unwrap()).map(|t| t.translation.x), Some(20.0));
        a.world_mut().resource_mut::<Poses>().demandes = Some(vec![Monument { modele: "autre".into(), ..deplace }]);
        assert!(montres(&mut a).is_empty());
        a.world_mut().resource_mut::<Poses>().demandes = None;
        // Un autre serveur n'a pas les mêmes.
        a.world_mut().resource_mut::<StateRes>().0.affichage = affichage(Vec::new());
        a.update();
        assert!(a.world().resource::<Poses>().source.is_empty());
    }
}
