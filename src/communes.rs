//! Communes de la publication (`communes.bin`) : leurs noms, leurs mairies, la centrale et l'usine d'eau qui les
//! desservent. Lues une fois, pour la vue contrôle, les alertes, l'électricité et les lumières de la nuit.

use bevy::prelude::*;

use beta1_common::communes::Communes;

use crate::app::{DonneesRes, Signaler};
use crate::donnees;
use crate::reseau::Requetes;

#[derive(Clone, Copy)]
struct Req;

/// Communes de la publication, une fois lues.
#[derive(Resource, Default)]
pub(crate) struct CommunesRes {
    communes: Option<Communes>,
    demandee: bool,
}

impl CommunesRes {
    /// Les communes, une fois lues.
    pub(crate) fn lues(&self) -> Option<&Communes> {
        self.communes.as_ref()
    }
}

/// Lecture des communes (jeu seulement).
pub struct CommunesPlugin;

impl Plugin for CommunesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CommunesRes>().insert_non_send(Requetes::<Req>::new()).add_systems(Update, charger);
    }
}

/// Demande `communes.bin` (ligne `communes` du MANIFESTE), puis le lit.
fn charger(
    requetes: NonSend<Requetes<Req>>,
    donnees: Res<DonneesRes>,
    mut c: ResMut<CommunesRes>,
    mut signaler: MessageWriter<Signaler>,
) {
    if !c.demandee
        && let (Some(p), Some(_)) = (&donnees.0.publications, &donnees.0.empreinte_communes)
    {
        requetes.get_essentiel(Req, &p.url_tiles("communes.bin"));
        c.demandee = true;
    }
    for (_, r) in requetes.drain() {
        let e = donnees.0.empreinte_communes.as_deref().unwrap_or_default();
        match donnees::lire("communes.bin", r.map(|rep| rep.octets), e, Communes::decode) {
            Ok(x) => {
                info!("communes : {}", x.communes().len());
                c.communes = Some(x);
            }
            Err(e) => {
                signaler.write(Signaler::Erreur(e));
            }
        }
    }
}
