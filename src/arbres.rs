//! Arbres (B-04, E-01) : semés au chargement d'une tile d'après l'occupation
//! du sol à 2 m, jamais stockés ; logique pure, testée en natif.
//!
//! La BD TOPO ne décrit que des surfaces (forêts de feuillus, de conifères,
//! mixtes, bois, haies, landes, vergers, peupleraies) : chaque case candidate
//! tire, par hachage de sa position, s'il y pousse un arbre, son essence, sa
//! taille et son orientation. Même tile → mêmes arbres, sur toutes les
//! machines, comme une graine de génération procédurale.
//!
//! Densité réaliste : l'IGN compte environ 650 arbres recensables par hectare
//! de forêt en moyenne. Une forêt fermée en reçoit ici environ 750 : un étage
//! dominant d'environ 200 grands arbres et un sous-étage d'environ 550 arbres
//! de 3 à 9 m, dessiné de près seulement (de loin, la canopée le cache).
//!
//! Rendu : un modèle d'essence tiré pour chaque arbre
//! ([`crate::modeles_arbres`]), mis à l'échelle et tourné. Trois paliers
//! selon la distance d'un morceau de 125 m à la caméra : de près, une instance
//! du modèle complet par arbre (le GPU dessine d'un coup toutes les instances
//! d'un même modèle) ; plus loin, le niveau simplifié puis la silhouette du
//! modèle (cartes croisées à la texture de son feuillage, [`Silhouette`]),
//! fusionnés en un maillage par morceau, comme les bâtiments. Chaque sommet porte sa normale,
//! son uv et sa couche de texture (couleur : alpha), et (uv_b) son poids de
//! flexion (0 au pied, 1 à la cime) et la phase de son arbre, que le shader
//! `arbres.wesl` plie dans le sens du vent.
//!
//! Feu (A-06) : un arbre dont la case a brûlé ([`Foret::bruler`]) prend la
//! version brûlée de son modèle (même squelette, sans feuillage, écorce
//! calcinée) ; le sous-étage brûlé disparaît. Seuls les morceaux touchés sont
//! refaits.

use beta1_common::geo::TileId;
use beta1_common::tile::codes::{OCC_FORESHORE, OCC_SALT, OCC_SEA, OCC_WATER};

use crate::batiments::hacher;
use crate::modeles_arbres::{Modeles, Region, Silhouette};
use crate::relief::{Maillage, Sol};
use crate::sol::{COTE, classe};

/// Côté d'un morceau (m).
pub const MORCEAU: f32 = 125.0;
/// Morceaux par côté de tile, et par tile (8 × 8).
pub const COTE_MORCEAUX: usize = 8;
pub const MORCEAUX: usize = COTE_MORCEAUX * COTE_MORCEAUX;

/// Essence, d'après la classe de végétation ; l'ordre est celui des codes de
/// `arbres.p24a`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Essence {
    /// Chêne, hêtre, frêne, orme, sycomore, bouleau ; arbres tropicaux en outre-mer.
    Feuillu = 0,
    /// Sapin, épicéa, pin ; arbres tropicaux en outre-mer.
    Conifere = 1,
    /// Peuplier.
    Peuplier = 2,
    /// Poirier, pommier.
    Fruitier = 3,
    /// Arbuste de lande ou de haie.
    Buisson = 4,
}

/// Un arbre : position (m depuis le centre de la tile), essence, hauteur (m), rotation (rad).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arbre {
    pub pos: [f32; 2],
    pub essence: Essence,
    pub hauteur: f32,
    pub rotation: f32,
    /// Graine : modèle, largeur et phase du vent.
    pub graine: u32,
    /// Sous-étage : dessiné de près seulement.
    pub sous_etage: bool,
}

/// Tirage dans [0, 1[.
fn tirage(h: u64, k: u64) -> f32 {
    (hacher(h ^ k.wrapping_mul(0x9E37_79B9)) >> 40) as f32 / (1u64 << 24) as f32
}

/// Règle de semis de l'étage dominant d'une classe de végétation (quartet bas
/// de l'occupation) : pas de la grille des candidats (cases de 2 m), probabilité.
fn regle(vegetation: u8) -> Option<(usize, f32)> {
    Some(match vegetation {
        // Forêts fermées : un candidat tous les 6 m, environ 200 arbres à l'hectare.
        1..=3 => (3, 0.72),
        // Bois.
        4 => (3, 0.55),
        // Haie : chaque case de 2 m de la haie.
        5 => (1, 0.2),
        // Lande ligneuse : quelques arbustes.
        6 => (3, 0.12),
        // Verger : rangs de 8 m.
        7 => (4, 0.9),
        // Peupleraie : rangs de 6 m.
        9 => (3, 0.92),
        // Forêt ouverte.
        10 => (3, 0.3),
        // Vigne et le reste : rien.
        _ => return None,
    })
}

/// Probabilité d'un arbre du sous-étage par case de 2 m (hors grille de l'étage
/// dominant) : environ 550 à l'hectare en forêt fermée.
fn sous_etage(vegetation: u8) -> f32 {
    match vegetation {
        1..=3 => 0.25,
        4 => 0.16,
        10 => 0.07,
        _ => 0.0,
    }
}

/// Essence et hauteur d'un arbre de la classe `vegetation`, tirées par `h`.
fn essence(vegetation: u8, h: u64) -> (Essence, f32) {
    let t = tirage(h, 11);
    let taille = |a: f32, b: f32| a + (b - a) * tirage(h, 12);
    match vegetation {
        2 => (Essence::Conifere, taille(13.0, 24.0)),
        3 | 10 if t < 0.45 => (Essence::Conifere, taille(11.0, 22.0)),
        5 if t < 0.35 => (Essence::Buisson, taille(2.0, 4.0)),
        5 => (Essence::Feuillu, taille(6.0, 13.0)),
        6 => (Essence::Buisson, taille(1.2, 3.0)),
        7 => (Essence::Fruitier, taille(3.5, 6.0)),
        9 => (Essence::Peuplier, taille(18.0, 26.0)),
        4 if t < 0.15 => (Essence::Conifere, taille(10.0, 18.0)),
        _ => (Essence::Feuillu, taille(10.0, 20.0)),
    }
}

/// Sème les arbres d'une tile : `occupation` brute (500 × 500, ligne 0 au sud)
/// et `classes` du sol (`sol::classes` : routes, pavés et bâti déjà posés
/// dessus, aucun arbre n'y pousse).
pub fn semer(tile: TileId, occupation: &[u8], classes: &[u8]) -> Vec<Arbre> {
    let mut v = Vec::new();
    if occupation.len() != COTE * COTE || classes.len() != COTE * COTE {
        return v;
    }
    let graine_tile = hacher(u64::from(tile.ix as u32) << 32 | u64::from(tile.iy as u32));
    for j in 0..COTE {
        for i in 0..COTE {
            let k = j * COTE + i;
            let o = occupation[k];
            if o & (OCC_WATER | OCC_FORESHORE | OCC_SEA | OCC_SALT) != 0
                || !matches!(classes[k], classe::FORET | classe::LANDE | classe::VERGER)
            {
                continue;
            }
            let veg = o & 15;
            let Some((pas, p)) = regle(veg) else { continue };
            let h = hacher(graine_tile ^ (k as u64).wrapping_mul(0x2545_F491_4F6C_DD1D));
            let dominant = i % pas == 0 && j % pas == 0;
            let (jeu, sous) = if dominant {
                if tirage(h, 1) >= p {
                    continue;
                }
                // Vergers et peupleraies en rangs, le reste dispersé dans sa case.
                (if matches!(veg, 7 | 9) { 0.3 } else { pas as f32 * 2.0 * 0.9 }, false)
            } else {
                if tirage(h, 5) >= sous_etage(veg) {
                    continue;
                }
                (1.8, true)
            };
            let x = i as f32 * 2.0 - 500.0 + 1.0 + (tirage(h, 2) - 0.5) * jeu;
            let y = j as f32 * 2.0 - 500.0 + 1.0 + (tirage(h, 3) - 0.5) * jeu;
            let (essence, mut hauteur) = essence(veg, h);
            if sous {
                // Jeune arbre de la même essence.
                hauteur = 3.0 + 6.0 * tirage(h, 6);
            }
            v.push(Arbre {
                pos: [x.clamp(-499.9, 499.9), y.clamp(-499.9, 499.9)],
                essence,
                hauteur,
                rotation: tirage(h, 4) * std::f32::consts::TAU,
                graine: (h >> 7) as u32,
                sous_etage: sous,
            });
        }
    }
    v
}

/// Morceau (0 à 63) d'un point de la tile.
pub fn morceau(p: [f32; 2]) -> usize {
    let c = |v: f32| (((v + 500.0) / MORCEAU) as usize).min(COTE_MORCEAUX - 1);
    c(p[1]) * COTE_MORCEAUX + c(p[0])
}

/// Centre d'un morceau (m depuis le centre de la tile).
pub fn centre_morceau(k: usize) -> [f32; 2] {
    let c = |i: usize| i as f32 * MORCEAU + MORCEAU / 2.0 - 500.0;
    [c(k % COTE_MORCEAUX), c(k / COTE_MORCEAUX)]
}

/// Palier de rendu d'un morceau, selon sa distance à la caméra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Palier {
    /// Instances des modèles : complet pour l'étage dominant, simplifié pour le sous-étage.
    Pres,
    /// Maillage fusionné : niveau 2 pour l'étage dominant, silhouettes pour le sous-étage.
    Moyen,
    /// Maillage fusionné : silhouettes de l'étage dominant seul.
    Loin,
    /// Maillage fusionné : silhouettes d'un dominant sur [`HORIZON_UN_SUR`],
    /// couronne élargie de [`HORIZON_ELARGI`] pour couvrir autant de sol
    /// (lisière et masses boisées vues de loin, au coût d'un cinquième des arbres).
    Horizon,
}

/// Rendu d'un arbre fusionné : niveau 2 du modèle, ou sa silhouette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rendu {
    Niveau2,
    Silhouette,
}

/// Triangles d'une silhouette : trois cartes verticales croisées et une
/// horizontale (vue de dessus), deux de plus pour le tronc d'une houppe haute.
fn triangles_silhouette(s: &Silhouette) -> usize {
    if s.tronc.is_some() { 12 } else { 8 }
}

/// Au palier horizon, un arbre dominant gardé sur ce nombre…
pub const HORIZON_UN_SUR: f32 = 5.0;
/// … et sa couronne élargie d'autant (≈ √5 : même surface couverte).
pub const HORIZON_ELARGI: f32 = 2.2;

/// Une instance d'un modèle : rang du modèle, niveau, pied (m, repère de la
/// tile, altitude comprise), rotation autour de la verticale, échelle (x, y, z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instance {
    pub modele: u16,
    pub niveau: u8,
    pub pied: [f32; 3],
    pub rotation: f32,
    pub echelle: [f32; 3],
}

/// Arbres d'une tile, rangés par morceau.
#[derive(Debug, Clone, Default)]
pub struct Foret {
    pub arbres: Vec<Arbre>,
    pub morceaux: Vec<Vec<u32>>,
    /// Région forestière du département de la tile : elle pondère les modèles.
    pub region: Region,
    /// Arbres brûlés, par rang.
    pub brules: Vec<bool>,
    /// Morceaux à refaire (des arbres y ont brûlé).
    pub sales: Vec<bool>,
    /// Cases brûlées déjà appliquées (nombre) : un nouvel état du feu les change.
    pub brulees_vues: u32,
}

impl Foret {
    /// Range des arbres par morceau.
    pub fn new(arbres: Vec<Arbre>, region: Region) -> Foret {
        let mut morceaux = vec![Vec::new(); MORCEAUX];
        for (k, a) in arbres.iter().enumerate() {
            morceaux[morceau(a.pos)].push(k as u32);
        }
        let n = arbres.len();
        Foret { arbres, morceaux, region, brules: vec![false; n], sales: vec![false; MORCEAUX], brulees_vues: 0 }
    }

    /// Marque brûlés les arbres dont la case l'est (`brulee(case)`, case = j × 500 + i) ;
    /// rend le nombre d'arbres nouvellement brûlés, et salit leurs morceaux.
    pub fn bruler(&mut self, brulee: impl Fn(u32) -> bool) -> usize {
        let mut n = 0;
        for (k, a) in self.arbres.iter().enumerate() {
            if self.brules[k] {
                continue;
            }
            let (i, j) = (((a.pos[0] + 500.0) / 2.0) as u32, ((a.pos[1] + 500.0) / 2.0) as u32);
            if brulee(j.min(499) * 500 + i.min(499)) {
                self.brules[k] = true;
                self.sales[morceau(a.pos)] = true;
                n += 1;
            }
        }
        n
    }

    /// Rangs des arbres du morceau `k` encore debout : le sous-étage brûlé a disparu.
    fn debout(&self, k: usize) -> impl Iterator<Item = usize> + '_ {
        self.morceaux[k].iter().map(|&i| i as usize).filter(|&i| !(self.brules[i] && self.arbres[i].sous_etage))
    }

    /// Modèle de l'arbre de rang `i` : celui de son essence, ou sa version brûlée.
    fn modele(&self, i: usize, modeles: &Modeles) -> u16 {
        let a = &self.arbres[i];
        let vivant = modeles.choisir(a.essence, a.graine, self.region);
        if self.brules[i] { modeles.brule(vivant, a.graine).unwrap_or(vivant) } else { vivant }
    }

    /// Instance de l'arbre de rang `i` au niveau `niveau`, pied enfoncé de 20 cm.
    fn instance(&self, i: usize, sol: &Sol, modeles: &Modeles, niveau: u8) -> Instance {
        let a = &self.arbres[i];
        let g = u64::from(a.graine);
        let largeur = a.hauteur * (0.85 + 0.3 * tirage(g, 1));
        let modele = self.modele(i, modeles);
        Instance {
            modele,
            niveau,
            pied: [a.pos[0], a.pos[1], sol.altitude(a.pos) - 0.2],
            rotation: a.rotation,
            echelle: [largeur, largeur, a.hauteur],
        }
    }

    /// Instances du morceau `k` (palier proche) : modèle complet pour l'étage
    /// dominant, niveau 1 pour le sous-étage, que la canopée cache en partie.
    pub fn instances(&self, k: usize, sol: &Sol, modeles: &Modeles) -> Vec<Instance> {
        self.debout(k).map(|i| self.instance(i, sol, modeles, if self.arbres[i].sous_etage { 1 } else { 0 })).collect()
    }

    /// Arbres du morceau `k` à fusionner au palier `palier` (moyen, loin ou horizon), avec leur rendu.
    fn a_fusionner(&self, k: usize, palier: Palier) -> impl Iterator<Item = (usize, Rendu)> + '_ {
        self.debout(k).filter_map(move |i| match (palier, self.arbres[i].sous_etage) {
            (Palier::Loin | Palier::Horizon, true) => None,
            (Palier::Horizon, false) => {
                (tirage(u64::from(self.arbres[i].graine), 3) < 1.0 / HORIZON_UN_SUR).then_some((i, Rendu::Silhouette))
            }
            (Palier::Moyen, false) => Some((i, Rendu::Niveau2)),
            _ => Some((i, Rendu::Silhouette)),
        })
    }

    /// Triangles d'un arbre fusionné (sans silhouette, un arbre brûlé garde son niveau 2).
    fn triangles_arbre(&self, i: usize, rendu: Rendu, modeles: &Modeles) -> usize {
        let Some(m) = modeles.modeles.get(self.modele(i, modeles) as usize) else { return 0 };
        match (rendu, &m.silhouette) {
            (Rendu::Silhouette, Some(s)) => triangles_silhouette(s),
            _ => m.niveaux[2].triangles(),
        }
    }

    /// Triangles du maillage fusionné du morceau `k` au palier `palier` (budget par image).
    pub fn triangles(&self, k: usize, palier: Palier, modeles: &Modeles) -> usize {
        self.a_fusionner(k, palier).map(|(i, r)| self.triangles_arbre(i, r, modeles)).sum()
    }

    /// Maillage fusionné du morceau `k` posé sur `sol`, au palier `palier` (moyen, loin ou horizon).
    pub fn mailler(&self, k: usize, sol: &Sol, palier: Palier, modeles: &Modeles) -> Maillage {
        let mut m = Maillage::default();
        for (i, rendu) in self.a_fusionner(k, palier) {
            let a = &self.arbres[i];
            let mut inst = self.instance(i, sol, modeles, 2);
            if palier == Palier::Horizon {
                inst.echelle[0] *= HORIZON_ELARGI;
                inst.echelle[1] *= HORIZON_ELARGI;
            }
            let Some(modele) = modeles.modeles.get(inst.modele as usize) else { continue };
            let phase = tirage(u64::from(a.graine), 2);
            if let (Rendu::Silhouette, Some(sil)) = (rendu, &modele.silhouette) {
                poser_silhouette(&mut m, &inst, sil, phase);
                continue;
            }
            let niv = &modele.niveaux[2];
            let (s, c) = inst.rotation.sin_cos();
            let base = m.positions.len() as u32;
            // Normales : inverse transposée de l'échelle, puis la rotation.
            let inv = inst.echelle.map(|e| 1.0 / e.max(1e-3));
            for (k, p) in niv.positions.iter().enumerate() {
                let (x, y) = (p[0] * inst.echelle[0], p[1] * inst.echelle[1]);
                m.positions.push([
                    inst.pied[0] + x * c - y * s,
                    inst.pied[1] + x * s + y * c,
                    inst.pied[2] + p[2] * inst.echelle[2],
                ]);
                let n = niv.normales.get(k).copied().unwrap_or([0.0, 0.0, 1.0]);
                let (nx, ny, nz) = (n[0] * inv[0], n[1] * inv[1], n[2] * inv[2]);
                let l = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                m.normales.push([(nx * c - ny * s) / l, (nx * s + ny * c) / l, nz / l]);
                // Couche de texture en alpha (lue par `arbres_plat.wesl`).
                m.couleurs.push([1.0, 1.0, 1.0, f32::from(niv.couches.get(k).copied().unwrap_or(0))]);
                m.uv.push(niv.uv.get(k).copied().unwrap_or_default());
                m.uv_b.push([p[2].clamp(0.0, 1.0), phase]);
            }
            m.indices.extend(niv.indices.iter().map(|i| base + i));
        }
        m
    }
}

/// Pose la silhouette `sil` de l'instance `inst` dans `m` : trois cartes
/// verticales croisées à 60° et une horizontale à mi-houppe, à la texture du
/// feuillage, normales tournées vers l'extérieur de la houppe (elle s'éclaire
/// comme un volume) ; deux cartes croisées d'écorce pour le tronc d'une houppe
/// haute. Poids de flexion et phase comme les maillages des modèles.
fn poser_silhouette(m: &mut Maillage, inst: &Instance, sil: &Silhouette, phase: f32) {
    let [ex, _, ez] = inst.echelle;
    let (r, bas, haut) = (sil.rayon * ex, sil.bas * ez, sil.haut * ez);
    let centre = (bas + haut) / 2.0;
    let pied = inst.pied;
    // Un quadrilatère : quatre coins (repère de l'arbre, pied à l'origine), couche ;
    // uv (0, 0) en haut à gauche de la couche.
    let mut quad = |coins: [[f32; 3]; 4], couche: u8, normales: [[f32; 3]; 4]| {
        let base = m.positions.len() as u32;
        for (k, (p, n)) in coins.iter().zip(normales).enumerate() {
            m.positions.push([pied[0] + p[0], pied[1] + p[1], pied[2] + p[2]]);
            m.normales.push(n);
            m.couleurs.push([1.0, 1.0, 1.0, f32::from(couche)]);
            m.uv.push([[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]][k]);
            m.uv_b.push([(p[2] / ez.max(1e-3)).clamp(0.0, 1.0), phase]);
        }
        m.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    };
    let unitaire = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
        [v[0] / l, v[1] / l, v[2] / l]
    };
    // Normale d'un coin : depuis le centre de la houppe, aplatie en hauteur.
    let normale = |p: [f32; 3]| unitaire([p[0], p[1], (p[2] - centre) * 0.6 + 0.3 * r]);
    for k in 0..3 {
        let a = inst.rotation + k as f32 * std::f32::consts::FRAC_PI_3;
        let (s, c) = a.sin_cos();
        let coins = [[-c * r, -s * r, bas], [c * r, s * r, bas], [c * r, s * r, haut], [-c * r, -s * r, haut]];
        quad(coins, sil.couche, coins.map(normale));
    }
    let z = centre + (haut - centre) * 0.3;
    let (s, c) = inst.rotation.sin_cos();
    let coin = |u: f32, v: f32| [(u * c - v * s) * r, (u * s + v * c) * r, z];
    let dessus = [coin(-1.0, -1.0), coin(1.0, -1.0), coin(1.0, 1.0), coin(-1.0, 1.0)];
    quad(dessus, sil.couche, dessus.map(|p| unitaire([p[0] * 0.4, p[1] * 0.4, r])));
    if let Some(ecorce) = sil.tronc {
        let l = (0.035 * ez).max(0.15);
        for k in 0..2 {
            let a = inst.rotation + k as f32 * std::f32::consts::FRAC_PI_2;
            let (s, c) = a.sin_cos();
            let coins = [[-c * l, -s * l, 0.0], [c * l, s * l, 0.0], [c * l, s * l, bas], [-c * l, -s * l, bas]];
            quad(coins, ecorce, coins.map(|p| unitaire([p[0], p[1], 0.0])));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modeles_arbres::tests::fichier;
    use beta1_common::tile::relief::Nodes;

    const TILE: TileId = TileId { ix: 102, iy: 6848 };

    /// Occupation uniforme de la classe `veg`, classes forêt.
    fn uniforme(veg: u8) -> (Vec<u8>, Vec<u8>) {
        (vec![veg; COTE * COTE], vec![classe::FORET; COTE * COTE])
    }

    #[test]
    fn semis_deterministe_et_dense() {
        let (o, c) = uniforme(1);
        let a = semer(TILE, &o, &c);
        assert_eq!(a, semer(TILE, &o, &c));
        // Forêt fermée : environ 200 dominants et 550 jeunes arbres à l'hectare (100 ha par tile).
        let dominants = a.iter().filter(|x| !x.sous_etage).count();
        assert!((17_000..23_000).contains(&dominants), "{dominants}");
        assert!((68_000..82_000).contains(&a.len()), "{}", a.len());
        assert!(a.iter().all(|x| x.essence == Essence::Feuillu));
        assert!(a.iter().filter(|x| !x.sous_etage).all(|x| (10.0..=20.0).contains(&x.hauteur)));
        assert!(a.iter().filter(|x| x.sous_etage).all(|x| (3.0..=9.0).contains(&x.hauteur)));
        assert!(a.iter().all(|x| x.pos[0].abs() < 500.0 && x.pos[1].abs() < 500.0));
        // Autre tile, autres arbres.
        assert_ne!(semer(TileId { ix: 103, iy: 6848 }, &o, &c)[..10], a[..10]);
        // Peupleraie : pas de sous-étage.
        let (o, c) = uniforme(9);
        assert!(semer(TILE, &o, &c).iter().all(|x| !x.sous_etage && x.essence == Essence::Peuplier));
    }

    #[test]
    fn rien_sur_les_routes_l_eau_et_la_prairie() {
        let (mut o, mut c) = uniforme(2);
        // Moitié sud : route ; quart nord-ouest : eau.
        for j in 0..COTE {
            for i in 0..COTE {
                if j < 250 {
                    c[j * COTE + i] = classe::ASPHALTE;
                } else if i < 250 {
                    o[j * COTE + i] |= OCC_WATER;
                }
            }
        }
        let a = semer(TILE, &o, &c);
        assert!(!a.is_empty());
        assert!(a.iter().all(|x| x.pos[1] > -2.0 && x.pos[0] > -2.0), "{:?}", a.iter().find(|x| x.pos[1] <= -2.0));
        assert!(a.iter().all(|x| x.essence == Essence::Conifere));
        let (o, _) = uniforme(0);
        assert!(semer(TILE, &o, &vec![classe::PRAIRIE; COTE * COTE]).is_empty());
        let (o, c) = uniforme(8);
        assert!(semer(TILE, &o, &c).is_empty(), "vigne");
        assert!(semer(TILE, &[], &[]).is_empty());
    }

    #[test]
    fn morceaux_paliers_et_maillage() {
        assert_eq!(morceau([-499.0, -499.0]), 0);
        assert_eq!(morceau([499.0, 499.0]), MORCEAUX - 1);
        assert_eq!(morceau([-100.0, 300.0]), 6 * 8 + 3);
        assert_eq!(centre_morceau(0), [-437.5, -437.5]);
        assert_eq!(morceau(centre_morceau(37)), 37);
        let modeles = Modeles::lire(&fichier(&[0, 1, 0])).unwrap();
        let (o, c) = uniforme(3);
        let f = Foret::new(semer(TILE, &o, &c), Region::Atlantique);
        assert_eq!(f.morceaux.iter().map(Vec::len).sum::<usize>(), f.arbres.len());
        let nodes = Nodes { side: 501, step: 2, cm: vec![1000; 501 * 501] };
        let sol = Sol::new(&nodes, Some(&o)).unwrap();
        let k = 20;
        let n = f.morceaux[k].len();
        let dominants = f.morceaux[k].iter().filter(|&&i| !f.arbres[i as usize].sous_etage).count();
        // De près : une instance par arbre, modèle complet pour les dominants.
        let inst = f.instances(k, &sol, &modeles);
        assert_eq!(inst.len(), n);
        assert_eq!(inst.iter().filter(|i| i.niveau == 0).count(), dominants);
        assert!(inst.iter().all(|i| (i.pied[2] - 9.8).abs() < 1e-3 && i.echelle[2] >= 3.0));
        // Moyen : niveau 2 (4 triangles ici) des dominants, silhouettes (8) du sous-étage ;
        // loin : silhouettes des dominants seuls.
        let moyen = f.mailler(k, &sol, Palier::Moyen, &modeles);
        let loin = f.mailler(k, &sol, Palier::Loin, &modeles);
        assert_eq!(moyen.indices.len() / 3, dominants * 4 + (n - dominants) * 8);
        assert_eq!(f.triangles(k, Palier::Moyen, &modeles), moyen.indices.len() / 3);
        assert_eq!(loin.indices.len() / 3, dominants * 8);
        assert_eq!(f.triangles(k, Palier::Loin, &modeles), dominants * 8);
        // Horizon : un dominant sur cinq environ, plus large, aussi haut.
        let horizon = f.mailler(k, &sol, Palier::Horizon, &modeles);
        let gardes = horizon.indices.len() / 3 / 8;
        assert_eq!(f.triangles(k, Palier::Horizon, &modeles), gardes * 8);
        let part = gardes as f32 / dominants as f32;
        assert!((0.12..0.28).contains(&part), "{gardes} sur {dominants}");
        let haut_h = horizon.positions.iter().map(|p| p[2]).fold(0.0, f32::max);
        assert!(haut_h <= 32.0, "{haut_h}");
        // Sol à 10 m : pieds au sol, poids de flexion 0 en bas et 1 à la cime.
        assert!(moyen.positions.iter().all(|p| p[2] >= 9.7));
        assert!(moyen.uv_b.iter().all(|u| (0.0..=1.0).contains(&u[0]) && (0.0..1.0).contains(&u[1])));
        assert!(moyen.uv_b.iter().any(|u| u[0] == 1.0));
        assert_eq!(moyen.positions.len(), moyen.normales.len());
        assert_eq!(moyen.positions.len(), moyen.couleurs.len());
        assert_eq!(moyen.positions.len(), moyen.uv.len());
        // Couche de texture en alpha : écorce (0) au tronc, feuillage (1) à la cime.
        assert!(moyen.couleurs.iter().all(|c| c[3] == 0.0 || c[3] == 1.0));
        assert!(moyen.couleurs.iter().any(|c| c[3] == 1.0));
        // Normales unitaires après échelle et rotation.
        assert!(moyen.normales.iter().all(|n| ((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() - 1.0).abs() < 1e-3));
        assert!(moyen.indices.iter().all(|&i| (i as usize) < moyen.positions.len()));
        // Arbres dans leur morceau, à l'échelle : dominants de 10 à 22 m sur un sol à 10 m.
        let c = centre_morceau(k);
        assert!(loin.positions.iter().all(|p| (p[0] - c[0]).abs() < 62.5 + 25.0 && (p[1] - c[1]).abs() < 62.5 + 25.0));
        let haut = loin.positions.iter().map(|p| p[2]).fold(0.0, f32::max);
        assert!((19.0..=32.0).contains(&haut), "{haut}");
    }
}
