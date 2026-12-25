//! Installations électriques d'une base (G-04, A-11), en vue 3D : au-dessus de chacune, ce qu'elle fait ou ce qui lui
//! manque ; la lumière et le halo des projecteurs allumés.
//!
//! Le serveur dit ce que fait chaque installation dans les drapeaux de sa construction (`C_INSTALLATION`). Ce qui lui
//! manque se dit toujours ; le reste s'éteint avec la couche « Cercles » ([`crate::calques`]).

use std::collections::HashMap;
use std::ops::AddAssign;

use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;

use beta1_common::catalogue::{Eclairage, Electrique};
use beta1_common::geo::Pos;
use beta1_common::protocol::{C_A_SEC, C_EN_SERVICE, C_INSTALLATION, C_SANS_COURANT};

use crate::app::{CameraPrincipale, GlobeRes, StateRes, VueRes, sol};
use crate::calques::{Calques, Couche};
use crate::charte::{AMI, KO};
use crate::etiquettes::{Noeuds, Regard, Toit, poser, preparer};
use crate::lumieres::{brume, carres};
use crate::rendu::MatHalo;
use crate::state::ClientState;
use crate::terrain::Terrain;

/// Tête du mât, d'après son modèle (m) : devant le pied, et au-dessus du sol.
const TETE: Vec3 = Vec3::new(0.7, 0.0, 6.6);
/// Rayon du halo d'un mât (m).
const HALO: f32 = 2.6;
/// Lumière d'un projecteur à diodes.
const COULEUR: [u8; 3] = [255, 246, 226];

/// Ce que fait une installation, en mots, et si quelque chose lui manque ; rien quand elle n'a rien à faire.
fn dire(e: Electrique, drapeaux: u8) -> Option<(&'static str, bool)> {
    Some(match (drapeaux & C_INSTALLATION, e) {
        (C_EN_SERVICE, Electrique::Groupe(_)) => ("En marche", false),
        (C_EN_SERVICE, Electrique::Eclairage(_)) => ("Allumé", false),
        (C_EN_SERVICE, Electrique::Eau(_)) => ("Traite l'eau", false),
        (C_SANS_COURANT, _) => ("Sans courant", true),
        (C_A_SEC, Electrique::Eau(_)) => ("Eau à livrer", true),
        (C_A_SEC, _) => ("À sec, carburant à livrer", true),
        _ => return None,
    })
}

/// Ce qu'on écrit au-dessus d'une installation ; de deux qui se touchent à l'écran, ce qui manque l'emporte.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fait {
    mots: &'static str,
    manque: bool,
}

impl AddAssign for Fait {
    fn add_assign(&mut self, o: Fait) {
        if o.manque && !self.manque {
            *self = o;
        }
    }
}

impl Fait {
    fn dire(&self) -> (String, Color) {
        (self.mots.to_owned(), if self.manque { KO } else { AMI })
    }
}

/// Une installation électrique reçue, qui fait quelque chose ou à qui il manque quelque chose.
struct Installation {
    numero: u32,
    pos: Pos,
    cap: u8,
    drapeaux: u8,
    genre: Electrique,
    /// Hauteur de sa construction (m).
    hauteur: f32,
}

fn installations(s: &ClientState) -> impl Iterator<Item = Installation> + '_ {
    let toutes = s.constructions.iter().flat_map(|(tile, l)| l.iter().map(move |c| (*tile, c)));
    toutes.filter(|(_, c)| c.drapeaux & C_INSTALLATION != 0).filter_map(|(tile, c)| {
        let t = s.catalogue.as_ref()?.constructions().get(usize::from(c.genre))?;
        Some(Installation {
            numero: c.numero,
            pos: Pos { tile, local: c.local },
            cap: c.cap,
            drapeaux: c.drapeaux,
            genre: t.electrique?,
            hauteur: t.hauteur,
        })
    })
}

/// Ce qui s'écrit : `tout`, ou seulement ce qui manque.
fn faits(s: &ClientState, tout: bool) -> Vec<Toit<Fait>> {
    let fait = |i: Installation| {
        let (mots, manque) = dire(i.genre, i.drapeaux)?;
        (tout || manque).then_some((i.pos, i.hauteur, Fait { mots, manque }))
    };
    installations(s).filter_map(fait).collect()
}

/// Étiquettes et lumières des installations (jeu seulement).
pub struct SoutienPlugin;

/// La sorte de ces étiquettes.
#[derive(Default)]
struct Installations;

impl Plugin for SoutienPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Projecteurs>()
            .add_systems(Startup, |mut c: Commands| preparer::<Installations>(&mut c, false))
            .add_systems(Update, (etiqueter, eclairer).after(crate::app::placer_camera));
    }
}

/// Place les étiquettes.
fn etiqueter((state, calques, regard): (Res<StateRes>, Res<Calques>, Regard), mut noeuds: Noeuds<Installations>) {
    let faits = faits(&state.0, calques.montre(Couche::Cercles));
    if let Some(e) = regard.etiquettes(&faits) {
        poser(&mut noeuds, &e, Fait::dire);
    }
}

/// Projecteurs allumés, par numéro de construction, et le halo qu'ils partagent.
#[derive(Resource, Default)]
struct Projecteurs {
    poses: HashMap<u32, Entity>,
    halo: Option<(Handle<Mesh>, Handle<MatHalo>)>,
}

/// La lumière d'un éclairage de rayon `e.rayon`, sans ombre portée : prise de haut, elle éclaire le sol d'un bord à
/// l'autre, comme le jeu le compte.
fn lumiere(e: Eclairage) -> (PointLight, Transform) {
    let hauteur = e.rayon / 2.0;
    let [r, v, b] = COULEUR;
    let lumiere = PointLight {
        color: Color::srgb_u8(r, v, b),
        intensity: crate::mobilier::flux(hauteur),
        range: hauteur.hypot(e.rayon),
        radius: 0.1,
        ..default()
    };
    (lumiere, Transform::from_translation(Vec3::Z * hauteur))
}

/// Allume les projecteurs que le serveur dit en service, les suit quand l'origine du rendu est recalée (C-01), éteint
/// les autres.
fn eclairer(
    mut commands: Commands,
    mut p: ResMut<Projecteurs>,
    (etat, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    fenetres: Query<&Window>,
    cameras: Query<Option<&DistanceFog>, With<CameraPrincipale>>,
    mut places: Query<&mut Transform>,
    (mut meshes, mut mats): (ResMut<Assets<Mesh>>, ResMut<Assets<MatHalo>>),
) {
    let (Some(v), Ok(brouillard)) = (&vue.0, cameras.single()) else { return };
    let visible =
        !globe.actif() && v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= crate::relief::VISIBLE;
    let allume = |i: Installation| match i.genre {
        Electrique::Eclairage(e) if i.drapeaux & C_EN_SERVICE != 0 && i.pos.tile.zone() == v.zone() => {
            Some((i.numero, (i.pos, i.cap, e)))
        }
        _ => None,
    };
    let allumes: HashMap<u32, (Pos, u8, Eclairage)> =
        if visible { installations(&etat.0).filter_map(allume).collect() } else { HashMap::new() };
    let Projecteurs { poses, halo } = &mut *p;
    poses.retain(|n, e| {
        let garde = allumes.contains_key(n);
        if !garde {
            commands.entity(*e).despawn();
        }
        garde
    });
    if allumes.is_empty() {
        return;
    }
    let (debut, fin) = brume(brouillard);
    let reglage = Vec4::new(1.0, HALO, debut, fin);
    if halo.is_none() {
        *halo = carres(&[(TETE.to_array(), COULEUR)]).map(|m| (meshes.add(m), mats.add(MatHalo { reglage })));
    }
    let Some((mesh, mat)) = halo.as_ref() else { return };
    if mats.get(mat).is_some_and(|m| m.reglage != reglage)
        && let Some(mut m) = mats.get_mut(mat)
    {
        m.reglage = reglage;
    }
    for (n, (pos, cap, e)) in allumes {
        let au_sol = Transform::from_translation(sol(v, Some(&*terrain), pos))
            .with_rotation(Quat::from_rotation_z(f32::from(cap) / 256.0 * std::f32::consts::TAU));
        match poses.get(&n) {
            Some(x) => {
                if let Ok(mut place) = places.get_mut(*x) {
                    place.set_if_neq(au_sol);
                }
            }
            None => {
                let halo = (Mesh3d(mesh.clone()), MeshMaterial3d(mat.clone()), NotShadowCaster, NotShadowReceiver);
                let x = commands.spawn((au_sol, Visibility::Inherited, children![lumiere(e), halo])).id();
                poses.insert(n, x);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::{GroupeElectrogene, IdRessource, TraitementEau, TypeConstruction};
    use beta1_common::protocol::{BATIE, C_MATERIAUX, ConstructionVue, INTACTE};

    use super::*;
    use crate::constructions::tests::{ICI, catalogue_de, types};

    const GROUPE: Electrique =
        Electrique::Groupe(GroupeElectrogene { ressource: IdRessource(0), par_heure: 20.0, rayon: 300.0 });
    const MAT: Electrique = Electrique::Eclairage(Eclairage { rayon: 80.0, attirance: 400.0 });
    const EAU: Electrique = Electrique::Eau(TraitementEau {
        brute: IdRessource(0),
        potable: IdRessource(1),
        par_heure: 2000.0,
        portee: 100.0,
        cuves: 20_000.0,
    });

    #[test]
    fn ce_que_fait_une_installation_en_mots() {
        assert_eq!(dire(GROUPE, C_EN_SERVICE), Some(("En marche", false)));
        assert_eq!(dire(GROUPE, C_A_SEC | C_MATERIAUX), Some(("À sec, carburant à livrer", true)));
        assert_eq!(dire(MAT, C_SANS_COURANT), Some(("Sans courant", true)));
        assert_eq!(dire(EAU, C_A_SEC), Some(("Eau à livrer", true)));
        // Le jour, cuves pleines, en réparation : rien à dire.
        assert_eq!(dire(EAU, C_MATERIAUX), None);
    }

    #[test]
    fn ce_qui_manque_se_dit_toujours() {
        let mut t = types();
        t[1] = TypeConstruction { electrique: Some(MAT), ..t[1].clone() };
        let vue = |numero, genre, drapeaux| ConstructionVue {
            numero,
            genre,
            local: ICI.local,
            cap: 0,
            niveau: 0,
            avancement: BATIE,
            drapeaux,
            vie: INTACTE,
        };
        let s = ClientState {
            catalogue: Some(catalogue_de(t)),
            constructions: [(ICI.tile, vec![vue(1, 1, C_EN_SERVICE), vue(2, 1, C_SANS_COURANT), vue(3, 0, 0)])].into(),
            ..ClientState::default()
        };
        let mots = |tout| faits(&s, tout).iter().map(|x| x.2.mots).collect::<Vec<_>>();
        assert_eq!(mots(true), ["Allumé", "Sans courant"]);
        assert_eq!(mots(false), ["Sans courant"]);
        // Réunies à l'écran : le manque l'emporte.
        let mut f = Fait { mots: "Allumé", manque: false };
        f += Fait { mots: "Sans courant", manque: true };
        assert_eq!(f.dire(), ("Sans courant".to_owned(), KO));
    }
}
