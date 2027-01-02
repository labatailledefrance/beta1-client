//! Fondu du relief vers la carte (C-02, P-25) : en s'éloignant, la carte d'état-major paraît peu à peu par-dessus
//! le relief, puis le remplace.
//!
//! La carte de fond est à plat, sous le relief, qui la cache. Pendant le fondu, chaque tuile à l'écran est dessinée
//! une seconde fois, par-dessus lui ([`MatPlat::dessus`]), à l'altitude du point visé : la caméra est d'aplomb,
//! routes et villages tombent les uns sur les autres. Comme une bascule progressive entre deux versions d'un
//! service : la nouvelle prend une part du trafic, puis tout, et l'ancienne s'arrête sans que personne le voie.

use std::collections::BTreeMap;

use bevy::prelude::*;

use super::camera::hauteur;
use super::{GlobeRes, Oeil, VueRes};
use crate::carte;
use crate::carte::tuiles::{CarteRes, TuileOubliee};
use crate::relief::{VISIBLE, part_de_carte};
use crate::rendu::couche::{Couche, Quad, couche, opacite};
use crate::rendu::{MatPlat, ORDRE_FONDU};

/// Seconde couche de chaque tuile de la carte, celle du fondu : faite la première fois.
#[derive(Resource, Default)]
pub(super) struct Fondus(BTreeMap<carte::Cle, Couche>);

/// Pose la carte par-dessus le relief, à l'opacité que veut la distance ; la cache hors du fondu.
#[allow(clippy::too_many_arguments)]
pub(super) fn fondre(
    mut commands: Commands,
    (vue, globe, oeil): (Res<VueRes>, Res<GlobeRes>, Res<Oeil>),
    quad: Res<Quad>,
    fenetres: Query<&Window>,
    (carte_res, mut oubliees, mut fondus): (Res<CarteRes>, MessageReader<TuileOubliee>, ResMut<Fondus>),
    mut mats: ResMut<Assets<MatPlat>>,
    mut poses: Query<(&mut Transform, &mut Visibility), With<Mesh3d>>,
) {
    for TuileOubliee(k) in oubliees.read() {
        // L'image est celle de la carte de fond, qui l'oublie.
        if let Some(c) = fondus.0.remove(k) {
            commands.entity(c.entite).despawn();
        }
    }
    let Some(v) = &vue.0 else { return };
    let dist = v.distance(hauteur(&fenetres));
    let part = if globe.actif() || dist > VISIBLE { 0.0 } else { part_de_carte(dist) };
    // Un seul niveau : deux tuiles l'une sur l'autre seraient plus opaques que leurs voisines.
    let niveau = carte::niveau(v.echelle);
    // L'altitude du point visé, telle que la caméra vient de la prendre.
    let sol = oeil.0.map_or(0.0, |(_, z)| z - v.oeil(dist, 0.0)[2]);
    for (&k, t) in carte_res.tuiles.iter() {
        let (zone, _, _, cote) = carte::emprise(k);
        if part <= 0.0 || k.0 != niveau || zone != v.zone() {
            if let Some(c) = fondus.0.get(&k)
                && let Ok((_, mut visible)) = poses.get_mut(c.entite)
            {
                visible.set_if_neq(Visibility::Hidden);
            }
            continue;
        }
        let image = &t.base.image;
        let c = fondus.0.entry(k).or_insert_with(|| {
            let c = couche(&mut commands, &quad, &mut mats, image.clone(), ORDRE_FONDU);
            if let Some(mut m) = mats.get_mut(&c.materiau) {
                m.dessus = true;
                // Sa mer s'efface devant la mer au large, comme celle de la carte de fond.
                m.reglage.y = 1.0;
            }
            c
        });
        opacite(&mut mats, c, part);
        // Pas encore là l'image où elle est faite.
        let Ok((mut pose, mut visible)) = poses.get_mut(c.entite) else { continue };
        let [x, y] = v.monde(carte::centre(k));
        *pose = Transform::from_xyz(x, y, sol).with_scale(Vec3::new(cote as f32, cote as f32, 1.0));
        visible.set_if_neq(Visibility::Inherited);
    }
}
