//! Communes de la publication (`communes.bin`) : leurs noms, leurs mairies, la centrale et l'usine d'eau qui les
//! desservent. Lues une fois, pour la vue contrôle, les alertes, l'électricité et les lumières de la nuit.

use bevy::prelude::*;

use beta1_common::carte::{SANS_COMMUNE, Tuile};
use beta1_common::communes::Communes;

use crate::chargement::Signaler;
use crate::donnees::{self, DonneesRes};
use crate::reseau::Requetes;

/// Couche qui peint la carte commune par commune.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParCommune {
    /// Qui tient la commune : la vue contrôle.
    Controle,
    /// Le courant de sa région.
    Electricite,
}

/// Communes d'une tuile de la carte, en palette : ce qu'il en faut garder pour repeindre la
/// vue contrôle sans garder la tuile (60 ko au lieu de 300).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunesTuile {
    /// Codes présents.
    pub palette: Vec<u32>,
    /// Indice dans la palette de chaque pixel, ligne 0 au nord ; `u16::MAX` : aucune commune.
    pub indices: Vec<u16>,
}

impl CommunesTuile {
    /// Depuis une tuile décodée.
    pub fn de(t: &Tuile) -> CommunesTuile {
        let mut palette: Vec<u32> = t.commune.iter().copied().filter(|&c| c != SANS_COMMUNE).collect();
        palette.sort_unstable();
        palette.dedup();
        let indices = t
            .commune
            .iter()
            .map(|c| palette.binary_search(c).map_or(u16::MAX, |k| k.min(usize::from(u16::MAX - 1)) as u16))
            .collect();
        CommunesTuile { palette, indices }
    }
}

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
