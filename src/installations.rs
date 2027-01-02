//! Couche « Constructions » (C-02) : les constructions bâties qui ont un rôle, partout dans le monde, sur la carte et le
//! globe. Un cadre carré les distingue des lieux, cerclés ([`crate::carte_lieux`]) ; dedans, la forme dit le rôle, sans
//! la couleur (C-08), et leur nom s'écrit sous le curseur. De près, elles se voient.

use bevy::prelude::*;

use beta1_common::catalogue::{Catalogue, IdConstruction, RoleConstruction};

use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::calques::{Calques, Couche};
use crate::carte_lieux::Survole;
use crate::charte::{AMI, PANNEAU, PAPIER};
use crate::interface::SourisSurInterface;
use crate::lieux::Forme;
use crate::options::elements::Element;
use crate::state::StateRes;

/// Symboles des constructions.
pub struct InstallationsPlugin;

impl Plugin for InstallationsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostStartup, poser_bulle).add_systems(
            Update,
            dessiner.in_set(crate::etapes::EtapeImage::Scene).run_if(crate::chargement::jeu_ouvert),
        );
    }
}

/// Demi-côté du cadre (pixels).
const PIXELS: f32 = 7.0;
/// Distance au curseur sous laquelle on dit son nom (pixels).
const SURVOL: f32 = 10.0;

/// Forme de chaque rôle.
fn forme(r: RoleConstruction) -> Forme {
    match r {
        RoleConstruction::Hopital => Forme::Plus,
        RoleConstruction::Incinerateur => Forme::Triangle,
        RoleConstruction::Fosse => Forme::Sautoir,
        RoleConstruction::Atelier => Forme::Hexagone,
        RoleConstruction::Depot => Forme::Carre,
        RoleConstruction::Groupe => Forme::Losange,
        RoleConstruction::Eau => Forme::Rond,
    }
}

/// Forme d'un type de construction du catalogue ; `None` : sans rôle, la carte ne le montre pas.
fn forme_du_type(c: &Catalogue, genre: u16) -> Option<Forme> {
    c.construction(IdConstruction(genre))?.role().map(forme)
}

/// Nom de la construction sous le curseur.
#[derive(Component)]
struct Bulle;

fn poser_bulle(mut commands: Commands) {
    commands.spawn((
        Bulle,
        Element::Bulles,
        Text::default(),
        TextColor(PAPIER),
        Node { position_type: PositionType::Absolute, padding: UiRect::axes(px(8), px(4)), ..default() },
        BackgroundColor(PANNEAU),
        Visibility::Hidden,
        crate::charte::EtiquetteCarte,
    ));
}

/// Dessine les constructions, et dit celle que le curseur montre.
fn dessiner(
    (c, state): (Res<Calques>, Res<StateRes>),
    (interface, lieu): (Res<SourisSurInterface>, Res<Survole>),
    (vue, globe): (Res<VueRes>, Res<GlobeRes>),
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<CameraPrincipale>>,
    mut bulles: Query<(&mut Text, &mut Node, &mut Visibility), With<Bulle>>,
    mut gizmos: Gizmos,
) {
    let Ok((mut texte, mut noeud, mut vis)) = bulles.single_mut() else { return };
    let cadre = (&vue.0, fenetres.single(), cameras.single(), &state.0.catalogue);
    let (Some(v), Ok(f), Ok((cam, gt)), Some(catalogue)) = cadre else { return };
    let loin = globe.actif() || v.distance(f.height()) > crate::relief::VISIBLE;
    if !loin || !c.montre(Couche::Installations) {
        vis.set_if_neq(Visibility::Hidden);
        return;
    }
    let oeil = gt.translation();
    let pixel = 2.0 * (crate::vue::FOV / 2.0).tan() / f.height().max(1.0);
    let planche = crate::positions::Planche::new(v, &globe, oeil);
    let portee = f.width().max(f.height()) * v.echelle * 2.0;
    // Sur un lieu, la bulle est la sienne : deux se cacheraient l'une l'autre.
    let curseur = f.cursor_position().filter(|_| !interface.0 && !lieu.montre());
    let mut dessous: Option<(f32, u16, Vec2)> = None;
    for x in &state.0.installations {
        let (Some(p), Some(forme)) = (planche.pos(x.pos, portee), forme_du_type(catalogue, x.genre)) else { continue };
        let r = PIXELS * pixel * (oeil - p).length();
        let q = Quat::from_rotation_arc(Vec3::Z, (oeil - p).normalize_or(Vec3::Z));
        if crate::accessibilite::contraste() {
            gizmos.rect(Isometry3d::new(p, q), Vec2::splat(2.4 * r), Color::BLACK);
        }
        gizmos.rect(Isometry3d::new(p, q), Vec2::splat(2.0 * r), AMI);
        crate::carte_lieux::figure(&mut gizmos, p, q, r * 0.6, forme, AMI);
        if let (Some(k), Ok(e)) = (curseur, cam.world_to_viewport(gt, p))
            && e.distance(k) <= SURVOL
            && dessous.is_none_or(|(plus_pres, ..)| e.distance(k) < plus_pres)
        {
            dessous = Some((e.distance(k), x.genre, e));
        }
    }
    let Some((_, genre, ecran)) = dessous else {
        vis.set_if_neq(Visibility::Hidden);
        return;
    };
    let t = catalogue.construction(IdConstruction(genre)).zip(state.0.textes.as_ref());
    let voulu = t.map(|(t, textes)| textes.texte(&format!("construction-{}", t.id))).unwrap_or_default();
    if texte.0 != voulu {
        texte.0 = voulu;
    }
    let echelle = crate::accessibilite::echelle_de(Element::Bulles);
    crate::charte::placer(&mut noeud, ecran / echelle + Vec2::new(14.0, 10.0));
    vis.set_if_neq(Visibility::Inherited);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_role_a_sa_forme() {
        use RoleConstruction::*;
        let formes = [Hopital, Incinerateur, Fosse, Atelier, Depot, Groupe, Eau].map(forme);
        for (k, f) in formes.iter().enumerate() {
            assert!(!formes[..k].contains(f), "{f:?} deux fois");
        }
    }
}
