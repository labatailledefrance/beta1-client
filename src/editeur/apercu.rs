//! Aperçu, dans le monde, de ce que le scénario ouvert change aux bâtiments (B-02) : ceux qu'il ajoute ou retire
//! retouchent les tiles comme en partie, les dégâts de départ prennent la place de ceux que le serveur enverrait.

use std::collections::BTreeSet;

use beta1_common::catalogue::Batiments;
use beta1_common::geo::TileId;
use beta1_common::surcharges::Retouches;
use beta1_common::tile::sections::Building;
use bevy::prelude::*;

use super::app::Edition;
use super::batiments::{changements, etats, objet_de};
use super::document::{Document, Id};
use crate::state::StateRes;
use crate::state::liaison::ModifierEtat;
use crate::terrain::{Retoucher, Terrain};

/// Ce que montre le monde.
#[derive(Resource, Default)]
pub(super) struct Montres {
    /// Ce que voulait le document au passage précédent.
    vus: Batiments,
    /// Ce qui est montré.
    montres: Option<Batiments>,
    retouches: Retouches,
    /// Bâtiments ajoutés du document, dans l'ordre où le jeu les numérote, après ceux des mods.
    ajoutes: Vec<Id>,
    des_mods: usize,
    /// Tiles aux dégâts montrés.
    endommagees: BTreeSet<TileId>,
}

impl Montres {
    /// L'objet du document qui change le bâtiment `b` de la tile `tile`, ou qui l'a posé.
    pub(super) fn objet(&self, doc: &Document, tile: TileId, b: &Building) -> Option<Id> {
        objet_de(doc, &self.ajoutes, self.des_mods, (tile, b.id))
    }
}

/// Montre les bâtiments du document, une fois qu'il n'a pas changé d'un passage à l'autre : un bâtiment qu'on glisse
/// ne fait pas relire ses tiles à chaque pas.
pub(super) fn montrer(
    ed: Res<Edition>,
    (state, terrain): (Res<StateRes>, Res<Terrain>),
    mut retouches: MessageWriter<Retoucher>,
    mut etat: MessageWriter<ModifierEtat>,
    mut montres: ResMut<Montres>,
) {
    let Some(c) = &state.0.catalogue else { return };
    let m = &mut *montres;
    let (voulus, ajoutes) = changements(ed.document());
    if m.vus == voulus && m.montres.as_ref() != Some(&voulus) {
        m.retouches = Retouches::new(c.batiments_changes(None).chain([&voulus]));
        m.des_mods = c.batiments_changes(None).map(|b| b.ajoutes.len()).sum();
        retouches.write(Retoucher(m.retouches.clone()));
        m.montres = Some(voulus.clone());
    }
    if m.montres.as_ref() == Some(&voulus) {
        m.ajoutes = ajoutes;
    }
    m.vus = voulus;

    let endommagees: BTreeSet<TileId> =
        m.retouches.iter().filter(|(_, r)| !r.endommages.is_empty()).map(|(t, _)| t).collect();
    etat.write_batch(m.endommagees.difference(&endommagees).map(|t| ModifierEtat::Degats(*t, None)));
    // Une tile qui arrive ou qu'on relit a ses propres rangs : ses états se refont.
    for (t, r) in m.retouches.iter().filter(|(t, _)| endommagees.contains(t)) {
        let Some(bati) = terrain.bati(t) else { continue };
        let e = etats(&bati.bats, &r.endommages);
        if state.0.degats.get(&t).is_none_or(|d| **d != e) {
            etat.write(ModifierEtat::Degats(t, Some(e)));
        }
    }
    m.endommagees = endommagees;
}
