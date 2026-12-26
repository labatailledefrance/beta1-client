//! Sous un hélicoptère (D-03) : le câble de son treuil, et le véhicule qu'il porte à l'élingue.

use beta1_common::affichage::GenreModele;
use beta1_common::catalogue::TypeAeronef;
use beta1_common::protocol::PhaseVol;

use super::dessin::{Modeles, modele_de};
use super::*;

const CABLE: Color = crate::charte::ENCRE;
/// Hauteur (m) des points d'accroche d'un véhicule.
const ACCROCHE: f32 = 1.8;
/// Dimensions (m) d'un véhicule dont on ne connaît pas le type.
const GABARIT: [f32; 2] = [5.0, 2.0];

/// Charge au bout d'une élingue de `longueur` m, l'hélicoptère étant à `h` m du sol : son recul derrière lui, sa distance
/// sous lui. Tant qu'il n'est pas plus haut que l'élingue est longue, elle est au sol, l'élingue tendue.
fn au_bout(h: f32, longueur: f32) -> (f32, f32) {
    let sous = h.clamp(0.0, longueur);
    ((longueur * longueur - sous * sous).max(0.0).sqrt(), sous)
}

/// Le câble du treuil de l'hélicoptère `a`, ou sa charge et ses élingues ; il est en `c`, à `h` m du sol, au cap `cap`.
pub(super) fn dessiner(
    state: &ClientState,
    (a, t): (&beta1_common::protocol::AeronefVue, &TypeAeronef),
    (c, h, cap): (Vec3, f32, f32),
    modeles: &mut Modeles,
    gizmos: &mut Gizmos,
) {
    let (Some(genre), Some(elingue)) = (a.charge, t.elingue) else {
        if let Some(treuil) = t.treuil.filter(|_| a.phase == PhaseVol::Treuil) {
            gizmos.line(c, c - Vec3::Z * h.min(treuil.hauteur), CABLE);
        }
        return;
    };
    let unite = state.catalogue.as_ref().and_then(|x| x.unites().get(usize::from(genre)));
    let (recul, sous) = au_bout(h, elingue.longueur);
    let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
    let centre = c - avant * recul - Vec3::Z * sous;
    let [l, w] = unite.and_then(|u| u.vehicule.as_ref()).map_or(GABARIT, |v| [v.longueur, v.largeur]);
    let coin = |x: f32, y: f32| centre + avant * (0.4 * l * x) + cote * (0.4 * w * y) + Vec3::Z * ACCROCHE;
    let coins = [(1.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0)].map(|(x, y)| coin(x, y));
    for p in coins {
        gizmos.line(c, p, CABLE);
    }
    let modele = modele_de(state, GenreModele::Unite, unite.map(|u| u.id.as_str()));
    match modele.filter(|m| modeles.vehicules.a_modele(m)) {
        Some(modele) => modeles.poses.push(crate::vehicules::PoseVehicule {
            numero: a.numero,
            // Une seconde pièce de l'hélicoptère, comme la voiture d'un train.
            voiture: 1,
            modele,
            centre,
            cap,
            echelle: 1.0,
            vol: None,
            tourelle: None,
            site: None,
            orientation: None,
        }),
        None => gizmos.linestrip(coins.into_iter().chain([coins[0]]), crate::charte::AMI),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_charge_ne_passe_pas_sous_le_sol() {
        // En vol, à l'aplomb ; posé, derrière lui ; entre les deux, l'élingue reste tendue.
        assert_eq!(au_bout(150.0, 12.0), (0.0, 12.0));
        assert_eq!(au_bout(0.0, 12.0), (12.0, 0.0));
        for h in [2.0, 6.0, 11.0, 12.0] {
            let (recul, sous) = au_bout(h, 12.0);
            assert!((recul.hypot(sous) - 12.0).abs() < 1e-3 && sous <= h);
        }
    }
}
