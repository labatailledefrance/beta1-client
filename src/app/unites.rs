//! Unités à terre dessinées (E-01, D-04) : véhicules et soldats à leur position extrapolée, leurs anneaux, le but de
//! celles qui sont choisies.
//!
//! Sur le relief, un anneau bleu au sol sous chaque soldat et véhicule qui n'est pas choisi, comme l'anneau des zombies
//! qui chassent : nos unités se repèrent dans une scène chargée ou par mauvais temps ; choisies, elles ont l'anneau de la
//! sélection, mordues, celui des mordus.

use beta1_common::affichage::GenreModele;
use beta1_common::geo::cap_radians;
use beta1_common::protocol::{U_MORDUE, UniteVue};

use super::dessin::{ANNEAU_PIEDS, HAUTEUR_EPAULE, HAUTEUR_TOURELLE, Modeles, dessiner_tirs, modele_de, modele_unite};
use super::gestes::Scene;
use super::roulages::Roulages;
use super::*;
use crate::charte::{AMI, CUIVRE, PAPIER};
use crate::extrapolation::Extrapolation;
use crate::fantassins::{DEFAUT, Geste, PoseFantassin};
use crate::liseres;
use crate::mesure::chronometrer;
use crate::selection::{RAYON_VEHICULE, rayon_vehicule};
use crate::state::ClientState;
use crate::vehicules::{PoseVehicule, SITE_TIR};

/// Ce qu'il faut savoir pour dessiner les unités, le même pour toutes.
pub(super) struct Unites<'a> {
    pub v: &'a Vue,
    /// `None` : de loin, sur la carte.
    pub relief: Option<&'a Terrain>,
    pub state: &'a ClientState,
    pub extrapolation: &'a Extrapolation,
    pub sel: &'a SelectionRes,
    pub roulages: &'a Roulages,
    /// Anneaux sous celles qui ne sont pas choisies (calque).
    pub cercles: bool,
    /// Mode épilepsie : des tirs sans éclat.
    pub calme: bool,
}

impl Unites<'_> {
    /// Dessine les unités et leurs tirs récents ; `serveur` : l'heure du serveur (s).
    pub fn dessiner(&self, serveur: f64, modeles: &mut Modeles, gizmos: &mut Gizmos) {
        let Unites { v, relief, state, .. } = *self;
        let pt = |p: Pos| pied(v, relief, p);
        let scene = chronometrer!("app::dessin : gestes", Scene::de(state, relief.is_some(), serveur));
        // Où l'on tire baissé, sur un pont ou d'un véhicule, et son canon au-dessus des pieds ou des roues.
        let mut canons: Vec<(Pos, Vec3)> = Vec::new();
        let tours = crate::postes::Tours::vues(relief, state);
        for u in &state.unites {
            let hauteur = tours.hauteur(u.pos) + crate::depannage::hauteur(u, &state.unites, state.catalogue.as_ref());
            let ici = self.extrapolation.position(u.numero).unwrap_or(u.pos);
            let pont = relief.map_or(0.0, |t| t.tablier(ici, Some(self.cap(u))));
            let pieds = pt(ici) + Vec3::Z * (hauteur + pont);
            if relief.is_none() {
                // Sur la carte, le symbole (taille fixe à l'écran) vient de `positions` : ici, le
                // seul trait vers le but d'une unité choisie.
                if self.choisie(u) {
                    self.vers_le_but(u, pieds, gizmos);
                }
            } else if u.vehicule.is_some() {
                let penche = self.vehicule(u, pieds, modeles, gizmos);
                canons.push((u.pos, Vec3::Z * (hauteur + pont) + penche * Vec3::Z * HAUTEUR_TOURELLE));
            } else {
                let vitesse = self.extrapolation.mouvement(u.numero).map_or(0.0, |m| m.vitesse);
                let types = state.catalogue.as_ref().map(|c| c.unites());
                let infirmier = types.and_then(|t| t.get(usize::from(u.genre))).is_some_and(|t| t.infirmier);
                let geste = scene.geste(u, vitesse, infirmier, hauteur > 0.0);
                let debout = (pont > 0.0).then_some(HAUTEUR_EPAULE);
                canons.extend(geste.canon().or(debout).map(|h| (u.pos, Vec3::Z * (h + pont))));
                self.soldat(u, pieds, (geste, scene.recul(u.pos)), modeles, gizmos);
            }
        }
        let d_ou = (&pt, &tours, &*canons);
        chronometrer!("app::dessin : tirs", dessiner_tirs(state, serveur, d_ou, (modeles.jets, self.calme), gizmos));
    }

    fn choisie(&self, u: &UniteVue) -> bool {
        self.sel.selection.0.contains(&u.numero)
    }

    /// Couleur du joueur qui la commande seul (H-03).
    fn joueur(&self, u: &UniteVue) -> Option<Color> {
        self.state.verrous.couleur(u.numero).map(crate::joueurs::couleur)
    }

    fn cap(&self, u: &UniteVue) -> f32 {
        self.extrapolation.cap(u.numero).unwrap_or(cap_radians(u.cap))
    }

    /// Le véhicule `u`, ses roues en `roues` : son modèle s'il est prêt (posé par `vehicules`), sinon un rectangle de 7 × 3 m et un trait
    /// vers l'avant. Il suit la pente sous ses roues, et rend son inclinaison.
    fn vehicule(&self, u: &UniteVue, roues: Vec3, modeles: &mut Modeles, gizmos: &mut Gizmos) -> Quat {
        let state = self.state;
        let roulage = self.roulages.de(u.numero).copied();
        let roues = roues + Vec3::Z * roulage.map_or(0.0, |r| r.releve);
        let penche = roulage.map_or(Quat::IDENTITY, |r| r.penche(self.cap(u)));
        let c = roues + penche * Vec3::Z * TRACES;
        // De loin, une taille minimale à l'écran.
        let k = (PIXELS_VEHICULE * self.v.echelle / RAYON_VEHICULE).max(1.0);
        let cap = self.cap(u);
        let id = state.catalogue.as_ref().and_then(|cat| cat.unites().get(usize::from(u.genre))).map(|t| t.id.as_str());
        match modele_de(state, GenreModele::Unite, id).filter(|m| modeles.vehicules.a_modele(m)) {
            Some(modele) => {
                let (tourelle, site) = self.pointage(u);
                modeles.poses.push(PoseVehicule {
                    echelle: k,
                    tourelle,
                    site,
                    penche,
                    roulage,
                    ..PoseVehicule::new(u.numero, modele, roues, cap)
                })
            }
            None => {
                let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
                let (l, w) = (avant * 3.5 * k, cote * 1.5 * k);
                gizmos.linestrip([c + l + w, c - l + w, c - l - w, c + l - w, c + l + w], AMI);
                gizmos.line(c, c + l * 1.4, AMI);
            }
        }
        let r = rayon_vehicule(state.catalogue.as_ref(), u.genre) * k;
        let sol = Isometry3d::new(c, penche);
        let joueur = self.joueur(u);
        if self.cercles && (joueur.is_some() || !self.choisie(u)) {
            gizmos.circle(sol, r * 1.15, joueur.unwrap_or(AMI)).resolution(20);
        }
        if self.choisie(u) {
            gizmos.circle(sol, r * 1.3, PAPIER).resolution(20);
            if let Some(b) = self.vers_le_but(u, c, gizmos) {
                gizmos.rect(Isometry3d::from_translation(b), Vec2::splat(r), PAPIER);
            }
        }
        penche
    }

    /// Cap de la tourelle du véhicule `u` et site de son canon (rad) : celui de l'artillerie se pointe vers le coup, haut,
    /// tant qu'elle tire ; en route, il reste à la pose du modèle.
    fn pointage(&self, u: &UniteVue) -> (Option<f32>, Option<f32>) {
        let tourelle = u.tourelle.map(cap_radians);
        let artillerie = self.state.catalogue.as_ref().is_some_and(|cat| crate::state::artillerie(cat, u.genre));
        match (artillerie, self.state.pointages.get(&u.numero)) {
            (true, Some(&(cap_tir, _))) => (Some(cap_tir), Some(SITE_TIR)),
            _ => (tourelle, None),
        }
    }

    /// Le soldat `u`, ses pieds en `pieds`, que son arme repousse de `recul` (0 à 1) : son personnage s'il est prêt (posé par
    /// `fantassins`), sinon un cercle et son cap.
    fn soldat(
        &self,
        u: &UniteVue,
        pieds: Vec3,
        (geste, recul): (Geste, f32),
        modeles: &mut Modeles,
        gizmos: &mut Gizmos,
    ) {
        let c = pieds + Vec3::Z * TRACES;
        let rayon = RAYON_UNITE.max(PIXELS_UNITE * self.v.echelle);
        let mordue = u.drapeaux & U_MORDUE != 0;
        let joueur = self.joueur(u);
        let couleur = if mordue { CUIVRE } else { joueur.unwrap_or(AMI) };
        let cap = self.cap(u);
        let personnage = modele_unite(self.state, u.genre).unwrap_or(DEFAUT);
        if modeles.fantassins.a_modele(personnage) {
            let modele = personnage.to_owned();
            let pente = if geste.allonge() { self.pente(u.pos, geste.cap().unwrap_or(cap)) } else { 0.0 };
            let (bascule, repousse) = geste.recul();
            let (pente, pieds) =
                (pente + bascule * recul, pieds - Vec2::from_angle(cap).extend(0.0) * repousse * recul);
            let penche = Quat::IDENTITY;
            let pose = PoseFantassin { numero: u.numero, place: 0, modele, pieds, cap, pente, penche, geste };
            modeles.poses_fantassins.push(pose);
            if !self.cercles {
                // Le personnage seul.
            } else if mordue {
                gizmos.circle(Isometry3d::from_translation(c), 0.7, couleur).resolution(12);
                if let Some(j) = joueur {
                    gizmos.circle(Isometry3d::from_translation(c), ANNEAU_PIEDS - 0.1, j).resolution(12);
                }
            } else if joueur.is_some() || !self.choisie(u) {
                // Comme l'anneau d'un zombie qui chasse, en bleu.
                gizmos.circle(Isometry3d::from_translation(c), ANNEAU_PIEDS, couleur).resolution(12);
            }
        } else {
            gizmos.circle(Isometry3d::from_translation(c), rayon, couleur).resolution(12);
            gizmos.line(c, c + Vec3::new(cap.cos(), cap.sin(), 0.0) * rayon * 2.0, couleur);
        }
        if self.choisie(u) {
            gizmos.circle(Isometry3d::from_translation(c), rayon * 1.8, PAPIER).resolution(16);
            if let Some(b) = self.vers_le_but(u, c, gizmos) {
                let x = rayon;
                gizmos.line(b - Vec3::new(x, x, 0.0), b + Vec3::new(x, x, 0.0), PAPIER);
                gizmos.line(b - Vec3::new(x, -x, 0.0), b + Vec3::new(x, -x, 0.0), PAPIER);
            }
        }
    }

    /// Pente du sol en `p` dans le sens de `cap` (rad), sur la longueur d'un homme à terre ; à plat sans relief.
    fn pente(&self, p: Pos, cap: f32) -> f32 {
        let a = |d: f32| self.relief?.altitude(p.offset([d * cap.cos(), d * cap.sin()]));
        let demi = 0.9;
        a(demi).zip(a(-demi)).map_or(0.0, |(devant, derriere)| (devant - derriere).atan2(2.0 * demi))
    }

    /// Trait de l'unité choisie `u`, dessinée en `c`, vers son but : son itinéraire réel s'il est connu, sinon tout droit.
    /// Rend le but, au sol ; `None` : elle n'en a pas.
    fn vers_le_but(&self, u: &UniteVue, c: Vec3, gizmos: &mut Gizmos) -> Option<Vec3> {
        let Unites { v, relief, .. } = *self;
        let but = sol(v, relief, u.but?);
        match self.state.itineraires.get(&u.numero).and_then(|i| i.restant(u.pos)) {
            Some(r) => {
                let suite = r.trace.iter().skip(1).map(|p| sol(v, relief, *p));
                liseres::suite(gizmos, v, std::iter::once(c).chain(suite), liseres::vers_but());
            }
            None => liseres::trait_(gizmos, v, c, but, liseres::vers_but()),
        }
        Some(but)
    }
}
