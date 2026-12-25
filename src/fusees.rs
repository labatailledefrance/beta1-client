//! Obus éclairants (A-11) : ce qu'une arme en tire, et la fusée ouverte, qui brûle en descendant sous son parachute. Sa
//! lumière est dans [`crate::lueurs`].
//!
//! Le serveur envoie une fusée ouverte parmi les munitions en vol, sans plus de temps de vol.

use bevy::prelude::*;

use beta1_common::catalogue::{Catalogue, Fusee, TypeArme, TypeBombe};
use beta1_common::protocol::{MunitionVue, Obus};

/// Rayon de la voile, et sa hauteur au-dessus de la fusée (m).
const VOILE: [f32; 2] = [3.0, 7.0];

/// L'obus de ce genre que tire cette arme, en tir indirect : le premier de ses munitions.
pub(crate) fn obus<'a>(c: &'a Catalogue, a: &TypeArme, genre: Obus) -> Option<&'a TypeBombe> {
    a.indirect?;
    let mut tires = a.munitions.iter().filter_map(|m| c.bombe(m.obus?));
    tires.find(|b| match genre {
        Obus::Explosif => !b.inerte(),
        Obus::Eclairant => b.fusee.is_some(),
    })
}

/// Cette munition est une fusée ouverte : ce qu'elle éclaire.
pub(crate) fn ouverte(c: Option<&Catalogue>, m: &MunitionVue) -> Option<Fusee> {
    c?.bombes().get(usize::from(m.bombe))?.fusee.filter(|_| m.reste == 0)
}

/// Sa voile et ses suspentes, au-dessus de `c` ; `k` : agrandie d'autant, vue de loin.
pub(crate) fn voile(gizmos: &mut Gizmos, c: Vec3, k: f32) {
    let toile = crate::charte::PAPIER;
    let centre = c + Vec3::Z * (VOILE[1] * k);
    gizmos.circle(Isometry3d::from_translation(centre), VOILE[0] * k, toile).resolution(16);
    for bord in [Vec3::X, Vec3::Y, Vec3::NEG_X, Vec3::NEG_Y] {
        gizmos.line(c, centre + bord * (VOILE[0] * k), toile.with_alpha(0.5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::catalogue_artillerie;
    use beta1_common::geo::{Pos, TileId};

    #[test]
    fn une_arme_tire_ce_que_dit_son_catalogue() {
        let c = catalogue_artillerie();
        let [direct, canon] = [0, 1].map(|k| &c.armes()[k]);
        assert_eq!(obus(&c, canon, Obus::Explosif).map(|b| b.id.as_str()), Some("obus-155"));
        assert_eq!(obus(&c, canon, Obus::Eclairant).map(|b| b.id.as_str()), Some("obus-155-eclairant"));
        assert!(obus(&c, direct, Obus::Explosif).is_none(), "en tir direct, pas de mission");
    }

    #[test]
    fn ouverte_quand_elle_ne_vole_plus() {
        let c = catalogue_artillerie();
        let ici = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0, 0.0] };
        let m =
            |bombe, reste| MunitionVue { numero: 1, bombe, pos: ici, hauteur: 0, cap: 0, tireur: 2, but: ici, reste };
        assert!(ouverte(Some(&c), &m(1, 0)).is_some());
        assert!(ouverte(Some(&c), &m(1, 20)).is_none(), "encore en vol");
        assert!(ouverte(Some(&c), &m(0, 0)).is_none(), "un obus explosif");
    }
}
