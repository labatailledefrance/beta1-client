//! Caméra du client : centre, échelle, origine du rendu, et vue envoyée au serveur.
//!
//! Le rendu travaille en mètres relatifs à une **origine** (une tile) proche de
//! la caméra : des f32 précis au millimètre. Au-delà de 5 km, l'origine est
//! recalée sur la tile de la caméra (C-01), comme on renumérote un sous-réseau
//! quand il déborde.

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{ClientMessage, RAYON_MAX};

/// Échelle de départ (m par pixel).
pub const ECHELLE_DEPART: f32 = 0.5;
/// Échelles extrêmes (m par pixel) : de la rue (5 cm) au pays (2 km : la métropole tient dans 600 pixels).
pub const ECHELLE_MIN: f32 = 0.05;
/// Voir [`ECHELLE_MIN`].
pub const ECHELLE_MAX: f32 = 2000.0;
/// Déplacement de la caméra au-delà duquel on renvoie la vue au serveur (m).
pub const RENVOI: f32 = 25.0;
/// Distance de l'origine au-delà de laquelle on la recale (m).
pub const RECALAGE: f32 = 5000.0;

/// Caméra.
#[derive(Debug, Clone, PartialEq)]
pub struct Vue {
    /// Centre de l'écran.
    pub centre: Pos,
    /// Mètres par pixel.
    pub echelle: f32,
    /// Origine des coordonnées du rendu.
    pub origine: TileId,
    envoyee: Option<Pos>,
}

impl Vue {
    /// Caméra centrée sur `centre`.
    pub fn new(centre: Pos) -> Vue {
        Vue { centre, echelle: ECHELLE_DEPART, origine: centre.tile, envoyee: None }
    }

    /// Coordonnées de rendu (m depuis le centre de la tile d'origine).
    pub fn monde(&self, p: Pos) -> [f32; 2] {
        Pos { tile: self.origine, local: [0.0, 0.0] }.vector_to(p)
    }

    /// Déplace la caméra de `pixels` (x vers la droite, y vers le haut de l'écran).
    pub fn deplacer(&mut self, pixels: [f32; 2]) {
        self.centre = self.centre.offset([pixels[0] * self.echelle, pixels[1] * self.echelle]);
    }

    /// Multiplie l'échelle par `facteur` (> 1 : on s'éloigne), dans les bornes.
    pub fn zoomer(&mut self, facteur: f32) {
        if facteur.is_finite() && facteur > 0.0 {
            self.echelle = (self.echelle * facteur).clamp(ECHELLE_MIN, ECHELLE_MAX);
        }
    }

    /// Saute à `centre` (autre territoire), à l'échelle `echelle` bornée ; la vue sera renvoyée.
    pub fn aller(&mut self, centre: Pos, echelle: f32) {
        self.centre = centre;
        self.origine = centre.tile;
        self.envoyee = None;
        self.echelle = ECHELLE_DEPART;
        self.zoomer(echelle / ECHELLE_DEPART);
    }

    /// Position sous le curseur : `curseur` en pixels depuis le coin haut gauche
    /// d'une fenêtre de `taille` pixels.
    pub fn depuis_ecran(&self, curseur: [f32; 2], taille: [f32; 2]) -> Pos {
        let d = [(curseur[0] - taille[0] / 2.0) * self.echelle, (taille[1] / 2.0 - curseur[1]) * self.echelle];
        self.centre.offset(d)
    }

    /// Zone de projection de la caméra.
    pub fn zone(&self) -> u8 {
        self.centre.tile.zone()
    }

    /// Recale l'origine si la caméra s'en est trop éloignée ; rend vrai s'il l'a fait.
    pub fn recaler(&mut self) -> bool {
        let m = self.monde(self.centre);
        if m[0].abs().max(m[1].abs()) > RECALAGE {
            self.origine = self.centre.tile;
            return true;
        }
        false
    }

    /// Vue à envoyer au serveur, si la caméra a assez bougé depuis la dernière.
    pub fn message(&mut self) -> Option<ClientMessage> {
        if self.envoyee.is_some_and(|e| e.distance(self.centre) < RENVOI) {
            return None;
        }
        self.envoyee = Some(self.centre);
        Some(ClientMessage::vue(self.centre, RAYON_MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    #[test]
    fn deplacement_et_echelle() {
        let mut v = Vue::new(BREST);
        v.deplacer([100.0, -40.0]);
        assert_eq!(v.monde(v.centre), [50.0, -20.0]);
        v.zoomer(1e6);
        assert_eq!(v.echelle, ECHELLE_MAX);
        v.zoomer(0.0);
        assert_eq!(v.echelle, ECHELLE_MAX);
        v.zoomer(1e-9);
        assert_eq!(v.echelle, ECHELLE_MIN);
    }

    #[test]
    fn vue_renvoyee_seulement_quand_elle_bouge() {
        let mut v = Vue::new(BREST);
        assert_eq!(v.message(), Some(ClientMessage::Vue { centre: BREST, rayon: RAYON_MAX }));
        assert_eq!(v.message(), None);
        v.deplacer([10.0, 0.0]);
        assert_eq!(v.message(), None, "5 m : pas de renvoi");
        v.deplacer([50.0, 0.0]);
        assert!(v.message().is_some(), "30 m : renvoi");
    }

    #[test]
    fn saut_vers_un_autre_territoire() {
        let mut v = Vue::new(BREST);
        let _ = v.message();
        let reunion = Pos { tile: TileId::from_zone(3, 340, 7660).unwrap_or(BREST.tile), local: [0.0, 0.0] };
        v.aller(reunion, 1e9);
        assert_eq!((v.zone(), v.origine, v.echelle), (3, reunion.tile, ECHELLE_MAX));
        assert_eq!(v.monde(v.centre), [0.0, 0.0]);
        assert!(v.message().is_some(), "vue renvoyée après le saut");
    }

    #[test]
    fn curseur_vers_le_monde() {
        let v = Vue::new(BREST);
        assert_eq!(v.depuis_ecran([400.0, 300.0], [800.0, 600.0]), BREST);
        // 100 pixels à droite et 40 vers le haut, à 0,5 m par pixel.
        assert_eq!(v.depuis_ecran([500.0, 260.0], [800.0, 600.0]), BREST.offset([50.0, 20.0]));
    }

    #[test]
    fn recalage_au_dela_de_5_km() {
        let mut v = Vue::new(BREST);
        v.echelle = 10.0;
        v.deplacer([400.0, 0.0]);
        assert!(!v.recaler(), "4 km : on garde l'origine");
        v.deplacer([200.0, 0.0]);
        assert!(v.recaler());
        assert_eq!(v.origine, TileId { ix: 152, iy: 6839 });
        assert!(v.monde(v.centre)[0].abs() < 500.0);
    }
}
