//! Polices de l'interface : demandées à la publication d'assets avant tout le reste, les poignées réservées tout de suite et
//! remplies à la réception. Qui a les URL les donne par [`Demander`] et attend [`PolicesRecues::pretes`].
//!
//! Par nos requêtes, comme le reste : bornées, réessayées après un 429, gardées dans le cache disque.

use bevy::prelude::*;

use crate::reseau::Requetes;

/// Polices de l'interface demandées.
pub(crate) const POLICES: u8 = 4;

/// Une police demandée : son rang dans [`Demander`].
#[derive(Clone, Copy)]
pub(crate) struct Rang(u8);

/// URL des polices, dans cet ordre : DotGothic16 (repli), texte, titres, OpenDyslexic.
#[derive(Message, Debug, Clone)]
pub(crate) struct Demander(pub(crate) [String; POLICES as usize]);

/// La police de repli manque : rien ne s'écrirait, le jeu ne s'ouvre pas.
#[derive(Message, Debug, Clone)]
pub(crate) struct PoliceRefusee(pub(crate) String);

/// Police de l'interface, une fois sa publication connue.
#[derive(Resource)]
pub(crate) struct Police(pub(crate) Handle<Font>);

/// Polices de l'interface, depuis la publication d'assets, réservées puis remplies ici à la
/// réception ; DotGothic16 en repli tant qu'elles manquent (publication d'avant).
#[derive(Resource)]
pub struct Polices {
    pub texte: Handle<Font>,
    pub titre: Handle<Font>,
    /// OpenDyslexic (option d'accessibilité), pour le texte comme pour les titres.
    pub dyslexie: Handle<Font>,
    /// Absente de la publication (publication d'avant) : l'option reste sans effet.
    pub dyslexie_absente: bool,
}

/// Polices reçues, chargées ou non.
#[derive(Resource, Default)]
pub(crate) struct PolicesRecues {
    nombre: u8,
    /// Poignées réservées à la demande, remplies à la réception.
    poignees: Option<[Handle<Font>; POLICES as usize]>,
}

impl PolicesRecues {
    /// Toutes reçues (chargées ou non) : un écran peut s'afficher, le reste se charger.
    pub(crate) fn pretes(&self) -> bool {
        self.nombre >= POLICES
    }
}

/// Réserve les poignées et demande les polices.
pub(crate) fn demander(
    mut commands: Commands,
    mut voulues: MessageReader<Demander>,
    requetes: NonSend<Requetes<Rang>>,
    fonts: Res<Assets<Font>>,
    mut recues: ResMut<PolicesRecues>,
) {
    for Demander(urls) in voulues.read() {
        let h = [(); POLICES as usize].map(|_| fonts.reserve_handle());
        for (k, url) in urls.iter().enumerate() {
            requetes.get_essentiel(Rang(k as u8), url);
        }
        commands.insert_resource(Police(h[0].clone()));
        commands.insert_resource(Polices {
            texte: h[1].clone(),
            titre: h[2].clone(),
            dyslexie: h[3].clone(),
            dyslexie_absente: false,
        });
        recues.poignees = Some(h);
    }
}

/// Polices reçues : remplit les poignées réservées ; sans la police de repli, le refus se dit ([`PoliceRefusee`]).
pub(crate) fn recevoir(
    requetes: NonSend<Requetes<Rang>>,
    mut recues: ResMut<PolicesRecues>,
    mut fonts: ResMut<Assets<Font>>,
    mut polices: Option<ResMut<Polices>>,
    mut refus: MessageWriter<PoliceRefusee>,
) {
    for (Rang(k), r) in requetes.drain() {
        recues.nombre += 1;
        // Une police arrivée change les tailles : ce qui les mesure recommence.
        if let Some(p) = &mut polices {
            p.set_changed();
        }
        let Some(h) = recues.poignees.as_ref().and_then(|p| p.get(usize::from(k))).cloned() else { continue };
        match r {
            Ok(rep) => {
                if fonts.insert(h.id(), Font::from_bytes(rep.octets)).is_err() {
                    warn!("police {k} : poignée invalide");
                }
            }
            Err(e) if k == 0 => {
                warn!("police : {e}");
                refus.write(PoliceRefusee(format!("police de l'interface : {e}")));
            }
            // Publication d'avant OpenDyslexic : l'option d'accessibilité reste sans effet.
            Err(e) if k == POLICES - 1 => {
                warn!("police OpenDyslexic absente ({e}) : option sans effet");
                if let Some(p) = &mut polices {
                    p.dyslexie_absente = true;
                }
            }
            // Publication d'avant les polices de la charte : DotGothic16 reste.
            Err(e) => warn!("police {k} absente ({e}) : police de repli"),
        }
    }
}
