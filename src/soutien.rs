//! Installations électriques d'une base (G-04, A-11), en vue 3D : au-dessus de chacune, ce qu'elle fait ou ce qui lui
//! manque ; les projecteurs allumés, que [`crate::lueurs`] éclaire.
//!
//! Le serveur dit ce que fait chaque installation dans les drapeaux de sa construction (`C_INSTALLATION`). Ce qui lui
//! manque se dit toujours ; le reste s'éteint avec la couche « Cercles » ([`crate::calques`]).

use std::ops::AddAssign;

use bevy::prelude::*;

use beta1_common::catalogue::Electrique;
use beta1_common::geo::Pos;
use beta1_common::protocol::{C_A_SEC, C_EN_SERVICE, C_INSTALLATION, C_SANS_COURANT};

use crate::app::StateRes;
use crate::calques::{Calques, Couche};
use crate::charte::{AMI, KO};
use crate::etiquettes::{Noeuds, Regard, Toit, poser, preparer};
use crate::lueurs::{Lueur, Sorte};
use crate::state::ClientState;

/// Tête du mât, d'après son modèle (m) : devant le pied, et au-dessus du sol.
const TETE: Vec3 = Vec3::new(0.7, 0.0, 6.6);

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

/// Étiquettes des installations (jeu seulement).
pub struct SoutienPlugin;

/// La sorte de ces étiquettes.
#[derive(Default)]
struct Installations;

impl Plugin for SoutienPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, |mut c: Commands| preparer::<Installations>(&mut c, false))
            .add_systems(Update, etiqueter.after(crate::app::placer_camera));
    }
}

/// Place les étiquettes.
fn etiqueter((state, calques, regard): (Res<StateRes>, Res<Calques>, Regard), mut noeuds: Noeuds<Installations>) {
    let faits = faits(&state.0, calques.montre(Couche::Cercles));
    if let Some(e) = regard.etiquettes(&faits) {
        poser(&mut noeuds, &e, Fait::dire);
    }
}

/// Projecteurs allumés : le serveur les dit en service.
pub(crate) fn projecteurs(s: &ClientState) -> impl Iterator<Item = Lueur> + '_ {
    installations(s).filter_map(|i| {
        let Electrique::Eclairage(e) = i.genre else { return None };
        let cap = Quat::from_rotation_z(f32::from(i.cap) / 256.0 * std::f32::consts::TAU);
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
mod tests {
    use beta1_common::catalogue::{Eclairage, GroupeElectrogene, IdRessource, TraitementEau, TypeConstruction};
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
        // Un seul a du courant : il éclaire.
        let allumes: Vec<_> = projecteurs(&s).map(|l| (l.numero, l.source, l.rayon)).collect();
        assert_eq!(allumes, [(1, TETE, 80.0)]);
        // Réunies à l'écran : le manque l'emporte.
        let mut f = Fait { mots: "Allumé", manque: false };
        f += Fait { mots: "Sans courant", manque: true };
        assert_eq!(f.dire(), ("Sans courant".to_owned(), KO));
    }
}
