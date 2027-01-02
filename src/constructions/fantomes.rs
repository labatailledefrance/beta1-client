//! Fantômes de ce qui est en main (un élément, la ligne d'un glisser, un plan) : bleus s'ils
//! tiennent, vermillon si le serveur les refuserait. Un fantôme n'est posé à neuf que quand son
//! modèle, sa teinte ou son remblai change ; sinon il se déplace : un plan en a des centaines.

use bevy::prelude::*;

use super::{
    Cle, FANTOME_BLEU, FANTOME_ROUGE, ModelesConstructions, Pose, nom_modele, poser_element, remblaye, transform,
};
use crate::app::VueRes;
use crate::state::StateRes;

/// Un fantôme montré.
#[derive(Clone, Copy)]
pub(super) struct Fantome {
    racine: Entity,
    cle: Cle,
    /// Un de ses maillages suit le sol sous l'emprise : son remblai, ou la forme d'un terrassement.
    remblai: bool,
}

impl Fantome {
    /// La même entité, au plus déplacée, montre-t-elle `cle` ? Avec un remblai, à la même place et
    /// au même cap seulement.
    fn convient(&self, cle: &Cle, remblai: bool) -> bool {
        let a = &self.cle;
        let en_place = || a.pos.distance(cle.pos) < 0.02 && a.cap == cle.cap && (a.base - cle.base).abs() < 1e-3;
        a.genre == cle.genre && a.teinte == cle.teinte && self.remblai == remblai && (!remblai || en_place())
    }
}

/// Montre ce qui est en main, dans l'ordre de ses éléments.
pub(crate) fn montrer(
    mut commands: Commands,
    (state, vue): (Res<StateRes>, Res<VueRes>),
    pose: Res<Pose>,
    mut m: ResMut<ModelesConstructions>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut transforms: Query<&mut Transform>,
) {
    let m = &mut *m;
    let (Some(prets), Some(v), Some(catalogue)) = (&m.prets, &vue.0, &state.0.catalogue) else { return };
    let montres = pose.montres();
    for f in m.fantomes.drain(montres.len().min(m.fantomes.len())..) {
        commands.entity(f.racine).despawn();
    }
    let mut suivants = Vec::with_capacity(montres.len());
    let mut anciens = std::mem::take(&mut m.fantomes).into_iter();
    for p in montres {
        let ancien = anciens.next();
        let Some(t) = catalogue.constructions().get(usize::from(p.genre)) else {
            if let Some(f) = ancien {
                commands.entity(f.racine).despawn();
            }
            continue;
        };
        let cle = Cle {
            genre: p.genre,
            teinte: if p.refus.is_some() { FANTOME_ROUGE } else { FANTOME_BLEU },
            pos: p.pos,
            cap: p.cap,
            niveau: p.niveau,
            base: p.base,
            pente: p.pente,
            vide: false,
        };
        let remblai = remblaye(&cle, &p.sols) || t.terrassement.is_some();
        let place = transform(v, cle.pos, cle.cap, (cle.base, cle.pente));
        let racine = match ancien {
            Some(f) if f.convient(&cle, remblai) => {
                if let Ok(mut tr) = transforms.get_mut(f.racine)
                    && *tr != place
                {
                    *tr = place;
                }
                f.racine
            }
            autre => {
                if let Some(f) = autre {
                    commands.entity(f.racine).despawn();
                }
                let modele = nom_modele(state.0.affichage.as_ref(), t).and_then(|n| prets.modeles.get(n));
                poser_element(&mut commands, &mut meshes, prets, modele, t, cle, p.sols, place)
            }
        };
        suivants.push(Fantome { racine, cle, remblai });
    }
    m.fantomes = suivants;
}
