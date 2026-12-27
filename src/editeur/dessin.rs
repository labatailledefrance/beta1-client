//! Dessin des objets du scénario : modèles du jeu sur le relief, traits ailleurs et de loin.

use std::hash::{DefaultHasher, Hash, Hasher};

use bevy::prelude::*;

use beta1_common::catalogue::{Catalogue, degres_scenario};
use beta1_common::emprise::Emprise;
use beta1_common::formation::deploiement;
use beta1_common::geo::{Pos, TileId, cap_radians};

use super::batiments::{self, Batiment};
use super::document::{Detail, Lieu, Rectangle, lieu_de, pos_de};
use super::flotte::Spot;
use super::placement::troupes;
use super::types::Types;
use crate::app::{TRACES, pied, sol};
use crate::terrain::Terrain;
use crate::vehicules::{PoseVehicule, SITE_ROUTE, VehiculesRes, Vol};

/// Rayon dégagé de zombies au départ autour d'un groupe quand le fichier n'en donne pas (m), comme au serveur.
pub(super) const RAYON_DEGAGE: f64 = 50.0;

/// Numéro d'un modèle posé : stable tant que l'objet, son rang et son modèle ne changent
/// pas ; bit de poids fort mis, loin des numéros du serveur.
pub(super) fn numero(cle: impl Hash) -> u32 {
    let mut h = DefaultHasher::new();
    cle.hash(&mut h);
    (h.finish() as u32) | 0x8000_0000
}

/// Ce qu'il faut pour dessiner un objet.
pub(super) struct Dessin<'a, 'g, 'w, 's> {
    pub(super) v: &'a crate::vue::Vue,
    pub(super) relief: Option<&'a Terrain>,
    pub(super) catalogue: Option<&'a Catalogue>,
    pub(super) types: &'a Types,
    pub(super) vehicules: &'a VehiculesRes,
    pub(super) poses: &'a mut Vec<PoseVehicule>,
    pub(super) gizmos: &'g mut Gizmos<'w, 's>,
}

impl Dessin<'_, '_, '_, '_> {
    fn sol(&self, p: Pos) -> Vec3 {
        sol(self.v, self.relief, p)
    }

    /// Où se pose un modèle en `p`.
    fn pied(&self, p: Pos) -> Vec3 {
        pied(self.v, self.relief, p)
    }

    /// Un modèle prêt et visible (sur le relief) : son nom.
    fn modele(&self, m: Option<&String>) -> Option<String> {
        m.filter(|m| self.relief.is_some() && self.vehicules.a_modele(m)).cloned()
    }

    /// Contour d'une emprise, posé sur le sol.
    pub(super) fn emprise(&mut self, e: &Emprise, couleur: Color) {
        let [ax, ay] = e.axe;
        let [l, w] = e.demi;
        let coin = |a: f32, b: f32| self.sol(e.centre.offset([a * ax - b * ay, a * ay + b * ax])) + Vec3::Z * 0.2;
        let coins = [coin(l, w), coin(-l, w), coin(-l, -w), coin(l, -w), coin(l, w)];
        self.gizmos.linestrip(coins, couleur);
    }

    /// Un objet du document au cap `cap` (1/256 de tour depuis l'est) ; `emprise` : celle d'une construction.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn objet(
        &mut self,
        cle: &impl Hash,
        p: Pos,
        cap: u8,
        detail: &Detail,
        emprise: Option<Emprise>,
        couleur: Color,
        choisi: bool,
    ) {
        let c = self.sol(p);
        // Taille minimale à l'écran : quelques pixels.
        let px = self.v.echelle;
        let radians = cap_radians(cap);
        let tourne = |x: f32, y: f32| tourne(radians, x, y);
        match detail {
            Detail::Groupe { rayon_degage, .. } | Detail::Formation { rayon_degage, .. } => {
                let troupes = troupes(self.catalogue, self.types, detail, p, cap);
                for (k, (unite, q)) in troupes.iter().enumerate() {
                    self.membre(&(cle, k), unite, *q, radians, couleur);
                }
                // Le point de l'objet : une croix ; choisi, son enveloppe et ce qu'il dégage de zombies.
                let r = (4.0 * px).max(1.0);
                self.gizmos.line(c - Vec3::X * r, c + Vec3::X * r, couleur);
                self.gizmos.line(c - Vec3::Y * r, c + Vec3::Y * r, couleur);
                if choisi {
                    self.liens(p, cap, detail, couleur.with_alpha(0.5));
                    let enveloppe = troupes.iter().map(|(_, q)| q.distance(p)).fold(0.0f32, f32::max);
                    let degage = rayon_degage.unwrap_or(RAYON_DEGAGE) as f32;
                    // Le rayon part de chaque groupe : celui d'une formation déborde d'autant son enveloppe.
                    let degage = if matches!(detail, Detail::Formation { .. }) { enveloppe + degage } else { degage };
                    for (rayon, couleur, cotes) in
                        [(enveloppe + 4.0, couleur, 32), (degage, couleur.with_alpha(0.35), 64)]
                    {
                        self.gizmos.circle(Isometry3d::from_translation(c), rayon, couleur).resolution(cotes);
                    }
                }
            }
            Detail::Aeronef { genre, .. } => self.aeronef(cle, genre, self.pied(p), radians, couleur, choisi),
            Detail::Construction { .. } => {
                // Le modèle est dessiné par le client (PosesConstructions) ; ici, le contour,
                // visible aussi de loin, et le sens de l'axe.
                if let Some(e) = emprise {
                    self.emprise(&e, couleur);
                    if choisi {
                        let [l, _] = e.demi;
                        self.gizmos.line(c + Vec3::Z * 0.2, c + Vec3::Z * 0.2 + tourne(l + 1.0, 0.0), couleur);
                    }
                } else {
                    self.croix(c, radians, couleur);
                }
            }
            Detail::Navire { genre, .. } => {
                // À flot, au niveau de la mer dessinée, comme au jeu : le modèle, sinon la coque.
                let t = self.types.navires.get(genre);
                let (longueur, largeur) = t.map_or((20.0, 6.0), |t| (t.longueur, t.largeur));
                if let Some(modele) = self.modele(t.and_then(|t| t.modele.as_ref())) {
                    self.poses.push(PoseVehicule {
                        numero: numero((cle, &modele)),
                        voiture: 0,
                        modele,
                        centre: self.pied(p),
                        cap: radians,
                        echelle: 1.0,
                        vol: None,
                        tourelle: None,
                        site: None,
                        orientation: None,
                    });
                }
                let (l, b) = ((longueur / 2.0).max(4.0 * px), (largeur / 2.0).max(2.0 * px));
                let coque = [(l, 0.0), (l * 0.7, b), (-l, b), (-l, -b), (l * 0.7, -b), (l, 0.0)];
                self.gizmos.linestrip(coque.map(|(x, y)| c + tourne(x, y)), couleur);
                if choisi {
                    self.gizmos.circle(Isometry3d::from_translation(c), l.max(10.0) * 1.1, couleur).resolution(48);
                }
            }
            Detail::Depot { rayon, .. } => {
                let r = (5.0 * px).max(3.0);
                let coins = [[r, r], [-r, r], [-r, -r], [r, -r], [r, r]];
                self.gizmos.linestrip(coins.map(|[x, y]| c + Vec3::new(x, y, 0.0)), couleur);
                let alpha = if choisi { 0.8 } else { 0.35 };
                self.gizmos
                    .circle(Isometry3d::from_translation(c), *rayon as f32, couleur.with_alpha(alpha))
                    .resolution(64);
            }
            Detail::Batiment(b) => self.batiment(lieu_de(p), degres_scenario(cap), b, couleur),
            // Retiré : une croix à sa place. Endommagé : la croix et son contour.
            Detail::Retrait { .. } => self.croix(c, 0.0, couleur),
            Detail::Degats { batiment, .. } => {
                self.croix(c, 0.0, couleur);
                self.contour(p.tile, *batiment, couleur);
            }
            Detail::Poche { batiment, .. } => {
                self.contour(p.tile, *batiment, couleur);
                self.gizmos.circle(Isometry3d::from_translation(c), (6.0 * px).max(4.0), couleur).resolution(24);
            }
            Detail::Fob { .. } | Detail::Site { .. } => {
                let r = (6.0 * px).max(5.0);
                self.gizmos.circle(Isometry3d::from_translation(c), r, couleur).resolution(24);
                // Un mât et son fanion.
                let haut = c + Vec3::Z * 3.0 * r;
                self.gizmos.linestrip([c, haut, haut + Vec3::new(r, 0.0, -0.4 * r), haut - Vec3::Z * 0.8 * r], couleur);
            }
        }
    }

    /// Une croix sur le sol.
    fn croix(&mut self, c: Vec3, radians: f32, couleur: Color) {
        let r = (4.0 * self.v.echelle).max(1.0);
        for y in [r, -r] {
            let bras = tourne(radians, r, y);
            self.gizmos.line(c - bras, c + bras, couleur);
        }
    }

    /// Contour au sol d'un bâtiment du monde, si sa tile est chargée.
    pub(super) fn contour(&mut self, tile: TileId, batiment: u64, couleur: Color) {
        let Some(contour) = self.relief.and_then(|r| r.contour(tile, batiment)) else { return };
        let coins: Vec<Vec3> = contour.into_iter().map(|p| self.sol(p) + Vec3::Z * 0.3).collect();
        self.gizmos.linestrip(coins.iter().chain(coins.first()).copied(), couleur);
    }

    /// Volume d'un bâtiment ajouté, au cap `cap` (degrés depuis le nord géographique), et un trait devant sa porte.
    pub(super) fn batiment(&mut self, lieu: Lieu, cap: f64, b: &Batiment, couleur: Color) {
        let Some(contour) = batiments::emprise(lieu, cap, b) else { return };
        let bas: Vec<Vec3> = contour.into_iter().map(|p| self.sol(p) + Vec3::Z * 0.2).collect();
        let toit = bas.iter().map(|p| p.z).fold(f32::MIN, f32::max) + b.hauteur as f32;
        let haut: Vec<Vec3> = bas.iter().map(|p| p.with_z(toit)).collect();
        for anneau in [&bas, &haut] {
            self.gizmos.linestrip(anneau.iter().chain(anneau.first()).copied(), couleur);
        }
        for (a, b) in bas.iter().zip(&haut) {
            self.gizmos.line(*a, *b, couleur);
        }
        let k = usize::from(b.porte);
        if let (Some(a), Some(z)) = (bas.get(k), bas.get((k + 1) % bas.len().max(1))) {
            let (milieu, centre) = ((*a + *z) / 2.0, bas.iter().sum::<Vec3>() / bas.len() as f32);
            let dehors = (*z - *a).cross(Vec3::Z).normalize_or_zero();
            let dehors = if dehors.dot(milieu - centre) < 0.0 { -dehors } else { dehors };
            self.gizmos.line(milieu, milieu + 3.0 * dehors, couleur);
        }
    }

    /// Un aéronef du type `genre` posé en `pied`, tourné de `radians` : son modèle, sinon un cercle et un trait.
    fn aeronef(&mut self, cle: &impl Hash, genre: &str, pied: Vec3, radians: f32, couleur: Color, choisi: bool) {
        let (px, c) = (self.v.echelle, pied + Vec3::Z * TRACES);
        let t = self.types.aeronefs.get(genre);
        if let Some(modele) = self.modele(t.and_then(|t| t.modele.as_ref())) {
            self.poses.push(PoseVehicule {
                numero: numero((cle, &modele)),
                voiture: 0,
                modele,
                centre: pied,
                cap: radians,
                echelle: 1.0,
                vol: Some(Vol::POSE),
                tourelle: None,
                site: None,
                orientation: None,
            });
        } else {
            let r = (6.0 * px).max(7.0);
            self.gizmos.circle(Isometry3d::from_translation(c), r, couleur).resolution(24);
            self.gizmos.line(c, c + tourne(radians, r * 1.6, 0.0), couleur);
        }
        if choisi {
            self.gizmos.circle(Isometry3d::from_translation(c), (8.0 * px).max(10.0), couleur).resolution(32);
        }
    }

    /// Un aéronef sur le pont de son navire.
    pub(super) fn au_pont(&mut self, cle: &impl Hash, genre: &str, spot: Spot, couleur: Color, choisi: bool) {
        let pied = self.pied(spot.pos) + Vec3::Z * spot.hauteur;
        self.aeronef(cle, genre, pied, cap_radians(spot.cap), couleur, choisi);
    }

    /// Un membre d'un groupe ou d'une formation : son modèle, sinon son gabarit (véhicule) ou un cercle.
    fn membre(&mut self, cle: &impl Hash, unite: &str, p: Pos, radians: f32, couleur: Color) {
        let (px, c) = (self.v.echelle, self.sol(p));
        let t = self.types.unites.get(unite);
        if let Some(modele) = self.modele(t.and_then(|t| t.modele.as_ref())) {
            self.poses.push(PoseVehicule {
                numero: numero((cle, &modele)),
                voiture: 0,
                modele,
                centre: self.pied(p),
                cap: radians,
                echelle: 1.0,
                vol: None,
                tourelle: None,
                site: t.filter(|t| t.artillerie).map(|_| SITE_ROUTE),
                orientation: None,
            });
        } else if let Some(t) = t.filter(|t| t.vehicule) {
            // Gabarit au sol, au cap du groupe (comme au déploiement).
            let [l, w] = t.gabarit.map(|x| x.max(4.0 * px) / 2.0);
            let coins = [[l, w], [-l, w], [-l, -w], [l, -w], [l, w]];
            self.gizmos.linestrip(coins.map(|[x, y]| c + tourne(radians, x, y)), couleur);
            self.gizmos.line(c, c + tourne(radians, l * 1.4, 0.0), couleur);
        } else {
            self.gizmos.circle(Isometry3d::from_translation(c), (3.0 * px).max(0.5), couleur).resolution(10);
        }
    }

    /// Traits du commandement d'une formation à chacune de ses subordonnées : qui dépend de qui.
    fn liens(&mut self, p: Pos, cap: u8, detail: &Detail, couleur: Color) {
        let Detail::Formation { modele, .. } = detail else { return };
        let Some((c, t)) = self.catalogue.zip(self.types.formations.get(modele)) else { return };
        let Some(d) = deploiement(c, t.indice, p, cap) else { return };
        let chef = self.sol(d.commandement) + Vec3::Z * 0.5;
        for (_, q) in d.subordonnees {
            let q = self.sol(q) + Vec3::Z * 0.5;
            self.gizmos.line(chef, q, couleur);
        }
    }
}

/// Point (`x` devant, `y` à gauche) tourné de `radians`.
fn tourne(radians: f32, x: f32, y: f32) -> Vec3 {
    let (s, c) = radians.sin_cos();
    Vec3::new(x * c - y * s, x * s + y * c, 0.0)
}

/// Bord d'un rectangle de tiles, posé sur le sol tous les 100 m.
pub(super) fn rectangle(
    v: &crate::vue::Vue,
    relief: Option<&Terrain>,
    r: &Rectangle,
    couleur: Color,
    gizmos: &mut Gizmos,
) {
    if v.zone() != r.zone {
        return;
    }
    let (x0, x1) = (f64::from(r.x[0]) * 1000.0, f64::from(r.x[1] + 1) * 1000.0);
    let (y0, y1) = (f64::from(r.y[0]) * 1000.0, f64::from(r.y[1] + 1) * 1000.0);
    let coins = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)];
    let mut points = Vec::new();
    for w in coins.windows(2) {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        let n = (((bx - ax).abs() + (by - ay).abs()) / 100.0).ceil().max(1.0) as usize;
        for k in 0..n {
            let f = k as f64 / n as f64;
            let l = Lieu { zone: r.zone, x: ax + (bx - ax) * f, y: ay + (by - ay) * f };
            if let Some(p) = pos_de(l) {
                points.push(sol(v, relief, p));
            }
        }
    }
    if let Some(&premier) = points.first() {
        points.push(premier);
    }
    gizmos.linestrip(points, couleur);
}
