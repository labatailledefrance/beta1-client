//! Bâtiments occupés (B-02), en vue 3D : au-dessus du toit, combien des nôtres y sont, et combien de zombies y sont entrés.
//! Le serveur envoie ceux qui sont proches de la vue. La couche « Cercles » ([`crate::calques`]) les éteint avec les cercles
//! des unités : c'est le repère de celles qu'on ne voit plus.

use std::ops::AddAssign;

use bevy::prelude::*;

use beta1_common::protocol::BatimentVue;

use crate::app::StateRes;
use crate::calques::{Calques, Couche};
use crate::charte::{AMI, KO};
use crate::etiquettes::{Noeuds, Regard, Toits, Valeurs, poser, preparer};

/// Qui est dans un bâtiment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Dedans {
    unites: u32,
    zombies: u32,
}

impl AddAssign for Dedans {
    fn add_assign(&mut self, o: Dedans) {
        self.unites += o.unites;
        self.zombies += o.zombies;
    }
}

impl Dedans {
    /// En mots, et en couleur : les zombies l'emportent.
    fn dire(&self) -> (String, Color) {
        let s = |n: u32| if n > 1 { "s" } else { "" };
        match (self.unites, self.zombies) {
            (n, 0) => (format!("{n} dedans"), AMI),
            (0, z) => (format!("{z} zombie{} dedans", s(z)), KO),
            (n, z) => (format!("{n} dedans, {z} zombie{}", s(z)), KO),
        }
    }
}

/// Qui est dans chaque bâtiment, par tile, identifiants croissants.
fn par_tile(batiments: &[BatimentVue]) -> Valeurs<Dedans> {
    let mut v: Valeurs<Dedans> = Valeurs::new();
    for b in batiments.iter().filter(|b| b.zombies > 0 || !b.occupants.is_empty()) {
        let dedans = Dedans { unites: b.occupants.len() as u32, zombies: b.zombies };
        v.entry(b.tile).or_default().push((b.batiment, dedans));
    }
    v.values_mut().for_each(|l| l.sort_unstable_by_key(|x| x.0));
    v
}

/// Étiquettes des bâtiments occupés (jeu seulement).
pub struct OccupesPlugin;

/// La sorte de ces étiquettes.
#[derive(Default)]
struct Occupes;

impl Plugin for OccupesPlugin {
    fn build(&self, app: &mut App) {
        // Sous le point visé : au-dessus, il y a celle des colons du même logement.
        app.add_systems(Startup, |mut c: Commands| preparer::<Occupes>(&mut c, true))
            .add_systems(Update, etiqueter.after(crate::app::placer_camera));
    }
}

/// Place les étiquettes.
fn etiqueter(
    (state, calques, regard): (Res<StateRes>, Res<Calques>, Regard),
    mut toits: Local<Toits<Valeurs<Dedans>, Dedans>>,
    mut noeuds: Noeuds<Occupes>,
) {
    let batiments: &[BatimentVue] = if calques.montre(Couche::Cercles) { &state.0.batiments } else { &[] };
    let valeurs = par_tile(batiments);
    let toits = toits.a_jour(valeurs.clone(), &valeurs, &regard.terrain);
    if let Some(e) = regard.etiquettes(toits) {
        poser(&mut noeuds, &e, Dedans::dire);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;

    #[test]
    fn qui_est_dedans_en_mots() {
        let dire = |unites, zombies| Dedans { unites, zombies }.dire();
        assert_eq!(dire(8, 0), ("8 dedans".to_owned(), AMI));
        assert_eq!(dire(8, 1), ("8 dedans, 1 zombie".to_owned(), KO));
        assert_eq!(dire(0, 3), ("3 zombies dedans".to_owned(), KO));
    }

    #[test]
    fn les_batiments_occupes_par_tile() {
        let b = |batiment, occupants: &[u32], zombies| BatimentVue {
            tile: BREST.tile,
            batiment,
            occupants: occupants.to_vec(),
            zombies,
        };
        let v = par_tile(&[b(9, &[1, 2], 0), b(4, &[], 3), b(5, &[], 0)]);
        let ici = vec![(4, Dedans { unites: 0, zombies: 3 }), (9, Dedans { unites: 2, zombies: 0 })];
        assert_eq!(v, [(BREST.tile, ici)].into());
    }
}
