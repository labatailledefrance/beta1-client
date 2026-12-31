//! Arbres (B-04, E-01) : semés au chargement d'une tile d'après l'occupation
//! du sol à 2 m, jamais stockés ; logique pure, testée en natif. Le semis est
//! celui du serveur ([`beta1_common::arbres`]), selon les peuplements du catalogue.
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
//!
//! Souffle (G-05) : le serveur envoie les souffles qui ont abattu des arbres de la tile ; le client en
//! tire les mêmes arbres couchés que lui ([`Foret::coucher`]), et sait donc quelles cases ils barrent.
//! Le génie les dégage avec les gravats ([`Foret::degager`]). En attendant cet état, au passage du front
//! d'une explosion nucléaire, `arbres.wesl` les couche lui-même, selon la même loi.

use std::collections::BTreeSet;

use beta1_common::arbres::{Arbre, barrees};
use beta1_common::catalogue::{Catalogue, Essence, TypeEssence, TypePeuplement};
use beta1_common::emprise::CASE;
use beta1_common::geo::TileId;
use beta1_common::protocol::SouffleArbres;
use beta1_common::tile::sections::{CELLS, GRID};
use bevy::math::Vec2;
use bevy::platform::collections::HashSet;

use crate::batiments::gravats::{CaseTile, Eboulis};
use crate::batiments::hacher;
use crate::modeles_arbres::{Modeles, Region, Silhouette};
use crate::relief::{Maillage, Sol};

/// Côté d'un morceau (m).
pub const MORCEAU: f32 = 125.0;
/// Morceaux par côté de tile, et par tile (8 × 8).
pub const COTE_MORCEAUX: usize = 8;
pub const MORCEAUX: usize = COTE_MORCEAUX * COTE_MORCEAUX;

/// Tirage `k` d'une graine, dans [0, 1[.
fn tirage(h: u64, k: u64) -> f32 {
    (hacher(h ^ k.wrapping_mul(0x9E37_79B9)) >> 40) as f32 / (1u64 << 24) as f32
}

/// Tenue d'une essence face au souffle, pour `arbres.wesl`, dans la couleur de ses sommets : part abattue
/// à surpression nulle (négative) et par psi, d'un souffle qui dure ; temps de réponse (s). Nulle : elle
/// ne tombe pas.
pub type Tenue = [f32; 3];

/// Celle d'une essence : la droite que suit [`beta1_common::catalogue::Chute::part`] entre 0 et 1.
fn tenue(e: &TypeEssence) -> Tenue {
    e.chute.map_or([0.0; 3], |c| {
        let pente = c.part(c.seuils[0], f32::INFINITY) / (c.seuils[0] - c.debut());
        [-pente * c.debut(), pente, c.reponse]
    })
}

/// Ce que le catalogue dit des arbres ; vide : rien ne pousse.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vegetation {
    pub essences: Vec<TypeEssence>,
    pub peuplements: Vec<TypePeuplement>,
}

impl Vegetation {
    pub fn de(c: &Catalogue) -> Vegetation {
        Vegetation { essences: c.essences().to_vec(), peuplements: c.peuplements().to_vec() }
    }

    /// Tenue de chaque essence, dans l'ordre de leurs codes.
    pub fn tenues(&self) -> [Tenue; Essence::TOUTES.len()] {
        Essence::TOUTES.map(|e| self.essences.iter().find(|x| x.essence == e).map_or([0.0; 3], tenue))
    }
}

/// Un arbre couché : sens de sa chute (unitaire), angle depuis la verticale (rad).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chute {
    pub sens: [f32; 2],
    pub angle: f32,
}

/// Bascule les vecteurs du repère d'un arbre debout : l'axe vertical vers le sens de sa chute.
fn basculer(chute: Option<Chute>) -> impl Fn([f32; 3]) -> [f32; 3] {
    let Chute { sens: [x, y], angle } = chute.unwrap_or(Chute { sens: [1.0, 0.0], angle: 0.0 });
    let (s, c) = angle.sin_cos();
    move |v| {
        // Le long de la chute, et l'écart que la bascule y met ; en travers, rien ne bouge.
        let u = v[0] * x + v[1] * y;
        let ecart = u * c + v[2] * s - u;
        [v[0] + ecart * x, v[1] + ecart * y, v[2] * c - u * s]
    }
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Palier {
    /// Instances des modèles : complet pour l'étage dominant, simplifié pour le sous-étage.
    Proche,
    /// Instances des modèles, tous simplifiés : quatre fois moins de cartes, deux fois plus grandes.
    Pres,
    /// Maillage fusionné : niveau 2 de l'étage dominant seul (le sous-étage, que la
    /// canopée cache, n'est dessiné que de près).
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

/// Au palier horizon, un arbre dominant gardé sur ce nombre…
pub const HORIZON_UN_SUR: f32 = 5.0;
/// … et sa couronne élargie d'autant (≈ √5 : même surface couverte).
pub const HORIZON_ELARGI: f32 = 2.2;

/// Une instance d'un modèle : rang du modèle, niveau, pied (m, repère de la
/// tile, altitude comprise), rotation autour de la verticale, échelle (x, y, z) ; couché : sa chute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instance {
    pub modele: u16,
    pub niveau: u8,
    pub pied: [f32; 3],
    pub rotation: f32,
    pub echelle: [f32; 3],
    pub chute: Option<Chute>,
    /// Il vient d'être abattu : on le voit tomber.
    pub tombe: bool,
}

/// Rendement (kt) à partir duquel `arbres.wesl` a déjà couché les arbres au passage du front : une
/// explosion nucléaire.
const DEJA_VU: f32 = 0.1;
/// Souffles appliqués d'un coup à une tile, au plus : chacun regarde tous ses arbres.
const SOUFFLES_A_LA_FOIS: usize = 16;
/// Hauteur où sa houppe tient la cime d'un arbre couché, en part de sa hauteur.
const HOUPPE: f32 = 0.12;
/// Pente au plus d'un arbre couché vers l'amont (rad) : `arbres.wesl` reconnaît un arbre couché à son axe.
const PENTE_MAX: f32 = 0.7;

/// Arbres d'une tile, rangés par morceau.
#[derive(Debug, Clone)]
pub struct Foret {
    tile: TileId,
    pub arbres: Vec<Arbre>,
    pub morceaux: Vec<Vec<u32>>,
    /// Région forestière du département de la tile : elle pondère les modèles.
    pub region: Region,
    /// Arbres brûlés, par rang.
    pub brules: Vec<bool>,
    /// Morceaux à refaire (des arbres y ont brûlé, y sont tombés ou en ont été dégagés).
    pub sales: Vec<bool>,
    /// Cases brûlées déjà appliquées (nombre) : un nouvel état du feu les change.
    pub brulees_vues: u32,
    /// Sens de la chute des arbres couchés, par rang.
    couches: Vec<Option<[f32; 2]>>,
    /// Arbres couchés que le génie a dégagés, ou arrachés par ses terrassements et ses constructions, par rang.
    degages: Vec<bool>,
    /// Cases de la tile que barrent des arbres couchés (une par bit ; vide : aucune), et celles qu'ils
    /// barrent chez ses voisines ; le génie en a peut-être dégagé depuis.
    barrees: Vec<u64>,
    barrees_dehors: BTreeSet<CaseTile>,
    /// Souffles de la tile déjà appliqués, et s'ils le sont tous.
    souffles_vus: usize,
    a_jour: bool,
    /// Cases dégagées déjà appliquées.
    eboulis: Eboulis,
    /// Arbres tombés depuis le dernier dessin de leur morceau, par rang.
    tombent: BTreeSet<u32>,
    /// Changements des arbres couchés ou dégagés : ce qui en dépend se refait quand il change.
    pub version: u32,
}

impl Foret {
    /// Range des arbres par morceau.
    pub fn new(tile: TileId, arbres: Vec<Arbre>, region: Region) -> Foret {
        let mut morceaux = vec![Vec::new(); MORCEAUX];
        for (k, a) in arbres.iter().enumerate() {
            morceaux[morceau(a.pos)].push(k as u32);
        }
        let n = arbres.len();
        Foret {
            tile,
            arbres,
            morceaux,
            region,
            brules: vec![false; n],
            sales: vec![false; MORCEAUX],
            brulees_vues: 0,
            couches: vec![None; n],
            degages: vec![false; n],
            barrees: Vec::new(),
            barrees_dehors: BTreeSet::new(),
            souffles_vus: 0,
            a_jour: false,
            eboulis: Eboulis::default(),
            tombent: BTreeSet::new(),
            version: 0,
        }
    }

    /// Couche les arbres qu'abattent les `souffles` reçus pour la tile, dans leur ordre : ceux qu'elle n'a
    /// pas encore vus, [`SOUFFLES_A_LA_FOIS`] au plus par appel. Leurs morceaux sont à refaire.
    pub fn coucher(&mut self, souffles: &[SouffleArbres], essences: &[TypeEssence]) {
        if souffles.len() < self.souffles_vus {
            self.relever();
        }
        let jusque = souffles.len().min(self.souffles_vus + SOUFFLES_A_LA_FOIS);
        // Les arbres abattus avant le chargement de la tile sont déjà au sol.
        let suivie = std::mem::replace(&mut self.a_jour, jusque == souffles.len());
        for s in &souffles[self.souffles_vus..jusque] {
            for k in beta1_common::arbres::coucher(s, self.tile, &self.arbres, essences, &mut self.couches) {
                self.barrer(k as usize, essences);
                self.sales[morceau(self.arbres[k as usize].pos)] = true;
                if suivie && s.kt < DEJA_VU {
                    self.tombent.insert(k);
                }
                self.version += 1;
            }
        }
        self.souffles_vus = jusque;
    }

    /// Une autre partie : la forêt est de nouveau debout.
    fn relever(&mut self) {
        self.couches.fill(None);
        self.degages.fill(false);
        self.sales.fill(true);
        self.barrees.clear();
        self.barrees_dehors.clear();
        self.tombent.clear();
        (self.souffles_vus, self.a_jour, self.version) = (0, false, self.version + 1);
    }

    /// L'arbre couché de rang `i` ferme les cases sous lui.
    fn barrer(&mut self, i: usize, essences: &[TypeEssence]) {
        let Some(sens) = self.couches[i] else { return };
        for (t, k) in barrees(self.tile, &self.arbres[i], sens, essences) {
            if t != self.tile {
                self.barrees_dehors.insert((t, k));
                continue;
            }
            if self.barrees.is_empty() {
                self.barrees = vec![0; CELLS.div_ceil(64)];
            }
            self.barrees[k as usize >> 6] |= 1 << (k & 63);
        }
    }

    /// Retire les arbres couchés que le génie a dégagés : la moitié au moins des cases qu'ils barrent, ou
    /// celle du pied d'un jeune arbre, qui n'en barre aucune.
    pub fn degager(&mut self, eboulis: &Eboulis, essences: &[TypeEssence]) {
        let nouvelles = self.eboulis.differences(eboulis, self.tile);
        self.eboulis = eboulis.clone();
        // Rectangle des cases qui viennent d'être dégagées : seuls comptent les arbres qui l'atteignent.
        let mut rect: Option<[[f32; 2]; 2]> = None;
        for c in nouvelles.into_iter().filter(|c| eboulis.degagee(*c)) {
            let p = self.centre(c);
            let [bas, haut] = rect.unwrap_or([p, p]);
            rect = Some([[bas[0].min(p[0]), bas[1].min(p[1])], [haut[0].max(p[0]), haut[1].max(p[1])]]);
        }
        let Some([bas, haut]) = rect else { return };
        for (i, a) in self.arbres.iter().enumerate() {
            let Some(sens) = self.couches[i].filter(|_| !self.degages[i]) else { continue };
            let portee = a.hauteur + CASE;
            if (0..2).any(|k| a.pos[k] < bas[k] - portee || a.pos[k] > haut[k] + portee) {
                continue;
            }
            let mut cases = barrees(self.tile, a, sens, essences);
            if cases.is_empty() {
                cases.push((self.tile, case(a.pos)));
            }
            if 2 * cases.iter().filter(|c| eboulis.degagee(**c)).count() >= cases.len() {
                self.degages[i] = true;
                self.sales[morceau(a.pos)] = true;
                self.version += 1;
            }
        }
    }

    /// Arrache les arbres qu'un fossé ou un talus a sous lui (B-05) : `dessus` dit si un point (m) y est. Comblé
    /// ou aplani, le terrain reste nu.
    pub fn arracher(&mut self, dessus: impl Fn([f32; 2]) -> bool) {
        for (i, a) in self.arbres.iter().enumerate() {
            if !self.degages[i] && dessus(a.pos) {
                self.degages[i] = true;
                self.sales[morceau(a.pos)] = true;
                self.version += 1;
            }
        }
    }

    /// Retire ce qui pousse sur les `cases` : une construction y est bâtie.
    pub fn defricher(&mut self, cases: &HashSet<u32>) {
        self.arracher(|p| cases.contains(&case(p)));
    }

    /// Centre d'une case, de cette tile ou d'une voisine (m, repère de la tile).
    fn centre(&self, (t, k): CaseTile) -> [f32; 2] {
        let (i, j) = (k as usize % GRID, k as usize / GRID);
        let de = |tuile: i32, k: usize| tuile as f32 * 1000.0 + (k as f32 + 0.5) * CASE - 500.0;
        [de(t.ix - self.tile.ix, i), de(t.iy - self.tile.iy, j)]
    }

    /// Un arbre couché de cette tile barre-t-il la case `c`, d'ici ou d'une voisine ?
    pub fn barre(&self, c: CaseTile) -> bool {
        let dessous = if c.0 == self.tile {
            self.barrees.get(c.1 as usize >> 6).is_some_and(|w| w >> (c.1 & 63) & 1 == 1)
        } else {
            self.barrees_dehors.contains(&c)
        };
        dessous && !self.eboulis.degagee(c)
    }

    /// Grands arbres encore là, et le sens de la chute de ceux qui sont couchés.
    pub fn grands(&self) -> impl Iterator<Item = (&Arbre, Option<[f32; 2]>)> {
        let vus = self.arbres.iter().zip(&self.couches).zip(&self.degages);
        vus.filter(|((a, _), degage)| !a.sous_etage && !**degage).map(|((a, couche), _)| (a, *couche))
    }

    /// Un arbre debout cache un point `a` à un œil en `de` (repère de la tile), à `bas` et `haut` mètres du sol : son tronc,
    /// ou son feuillage à la hauteur où passe le regard, à la louche (chaque modèle a le sien).
    pub fn cache(&self, (de, haut): ([f32; 2], f32), (a, bas): ([f32; 2], f32)) -> bool {
        /// Rayon d'un tronc (m), rayon du houppier et hauteur du fût, en parts de la hauteur de l'arbre.
        const TRONC: f32 = 0.4;
        const HOUPPIER: f32 = 0.22;
        const FUT: f32 = 0.35;
        let (oeil, d) = (Vec2::from(de), Vec2::from(a) - Vec2::from(de));
        let masque = |x: &Arbre| {
            let p = Vec2::from(x.pos) - oeil;
            let s = (p.dot(d) / d.length_squared().max(1e-6)).clamp(0.0, 1.0);
            let (ecart, h) = ((p - d * s).length(), haut + (bas - haut) * s);
            let fut = if x.sous_etage || x.essence == Essence::Buisson { 0.0 } else { FUT * x.hauteur };
            ecart < TRONC || ecart < HOUPPIER * x.hauteur && (fut..x.hauteur).contains(&h)
        };
        let (k, autre) = (morceau(de), morceau(a));
        let ici = self.presents(k).chain(self.presents(autre).filter(|_| autre != k));
        ici.filter(|&i| self.couches[i].is_none()).any(|i| masque(&self.arbres[i]))
    }

    /// Le morceau `k` est dessiné : ses arbres abattus sont au sol.
    pub fn dessine(&mut self, k: usize) {
        self.sales[k] = false;
        let arbres = &self.arbres;
        self.tombent.retain(|&i| morceau(arbres[i as usize].pos) != k);
    }

    /// Marque brûlés les arbres dont la case l'est (`brulee(case)`, case = j × 500 + i) ;
    /// rend le nombre d'arbres nouvellement brûlés, et salit leurs morceaux.
    pub fn bruler(&mut self, brulee: impl Fn(u32) -> bool) -> usize {
        self.marquer(|p| brulee(case(p)))
    }

    /// Calcine les arbres que l'éclair d'une explosion a brûlés sur pied (`calcine(pied de l'arbre)`, G-05) : la
    /// même version sans feuilles que ceux d'un incendie ; rend leur nombre.
    pub fn calciner(&mut self, calcine: impl Fn([f32; 2]) -> bool) -> usize {
        self.marquer(calcine)
    }

    fn marquer(&mut self, brule: impl Fn([f32; 2]) -> bool) -> usize {
        let mut n = 0;
        for (k, a) in self.arbres.iter().enumerate() {
            if self.brules[k] {
                continue;
            }
            if brule(a.pos) {
                self.brules[k] = true;
                self.sales[morceau(a.pos)] = true;
                n += 1;
            }
        }
        n
    }

    /// Rangs des arbres du morceau `k` encore là, debout ou couchés : le sous-étage brûlé et ceux que le
    /// génie a dégagés ont disparu.
    fn presents(&self, k: usize) -> impl Iterator<Item = usize> + '_ {
        let disparu = |i: usize| self.degages[i] || self.brules[i] && self.arbres[i].sous_etage;
        self.morceaux[k].iter().map(|&i| i as usize).filter(move |&i| !disparu(i))
    }

    /// Chute de l'arbre de rang `i`, s'il est couché : il suit la pente, tenu un peu au-dessus du sol par
    /// sa houppe.
    fn chute(&self, i: usize, sol: &Sol) -> Option<Chute> {
        let (sens, a) = (self.couches[i]?, &self.arbres[i]);
        let cime = [0, 1].map(|k| a.pos[k] + sens[k] * a.hauteur);
        let monte = sol.altitude(cime) - sol.altitude(a.pos) + HOUPPE * a.hauteur;
        Some(Chute { sens, angle: std::f32::consts::FRAC_PI_2 - monte.atan2(a.hauteur).min(PENTE_MAX) })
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
            chute: self.chute(i, sol),
            tombe: self.tombent.contains(&(i as u32)),
        }
    }

    /// Instances du morceau `k` au palier `palier` (proche ou près) : au plus proche, modèle complet pour l'étage
    /// dominant ; sinon, et pour le sous-étage que la canopée cache en partie, niveau 1.
    pub fn instances(&self, k: usize, sol: &Sol, palier: Palier, modeles: &Modeles) -> Vec<Instance> {
        let complet = |i: usize| palier == Palier::Proche && !self.arbres[i].sous_etage;
        self.presents(k).map(|i| self.instance(i, sol, modeles, if complet(i) { 0 } else { 1 })).collect()
    }

    /// Arbres du morceau `k` à fusionner au palier `palier` (moyen, loin ou horizon), avec leur rendu.
    fn a_fusionner(&self, k: usize, palier: Palier) -> impl Iterator<Item = (usize, Rendu)> + '_ {
        self.presents(k).filter_map(move |i| match (palier, self.arbres[i].sous_etage) {
            (_, true) => None,
            (Palier::Horizon, false) => {
                (tirage(u64::from(self.arbres[i].graine), 3) < 1.0 / HORIZON_UN_SUR).then_some((i, Rendu::Silhouette))
            }
            (Palier::Moyen, false) => Some((i, Rendu::Niveau2)),
            _ => Some((i, Rendu::Silhouette)),
        })
    }

    /// Maillage fusionné du morceau `k` posé sur `sol`, au palier `palier` (moyen, loin ou horizon) ;
    /// `tenues` : celles des essences ([`Vegetation::tenues`]).
    pub fn mailler(&self, k: usize, sol: &Sol, palier: Palier, modeles: &Modeles, tenues: &[Tenue]) -> Maillage {
        let mut m = Maillage::default();
        for (i, rendu) in self.a_fusionner(k, palier) {
            let a = &self.arbres[i];
            let mut inst = self.instance(i, sol, modeles, 2);
            if palier == Palier::Horizon {
                inst.echelle[0] *= HORIZON_ELARGI;
                inst.echelle[1] *= HORIZON_ELARGI;
            }
            let Some(modele) = modeles.modeles.get(inst.modele as usize) else { continue };
            // Phase tirée de l'orientation de l'arbre : le shader la retrouve aussi sur une instance
            // (l'arbre abattu ou debout est le même de près et de loin,
            // [`beta1_common::arbres::alea_souffle`]).
            let phase = (a.rotation / std::f32::consts::TAU).rem_euclid(1.0);
            let tenue = tenues.get(a.essence as usize).copied().unwrap_or_default();
            if let (Rendu::Silhouette, Some(sil)) = (rendu, &modele.silhouette) {
                poser_silhouette(&mut m, &inst, sil, phase, tenue);
                continue;
            }
            let bascule = basculer(inst.chute);
            // Couché, ni le vent ni le souffle ne le bougent plus.
            let souple = if inst.chute.is_some() { 0.0 } else { 1.0 };
            let niv = &modele.niveaux[2];
            let (s, c) = inst.rotation.sin_cos();
            let base = m.positions.len() as u32;
            // Normales : inverse transposée de l'échelle, puis la rotation.
            let inv = inst.echelle.map(|e| 1.0 / e.max(1e-3));
            for (k, p) in niv.positions.iter().enumerate() {
                let (x, y) = (p[0] * inst.echelle[0], p[1] * inst.echelle[1]);
                let d = bascule([x * c - y * s, x * s + y * c, p[2] * inst.echelle[2]]);
                m.positions.push([inst.pied[0] + d[0], inst.pied[1] + d[1], inst.pied[2] + d[2]]);
                let n = niv.normales.get(k).copied().unwrap_or([0.0, 0.0, 1.0]);
                let (nx, ny, nz) = (n[0] * inv[0], n[1] * inv[1], n[2] * inv[2]);
                let l = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
                m.normales.push(bascule([(nx * c - ny * s) / l, (nx * s + ny * c) / l, nz / l]));
                let lire = |v: &[f32]| v.get(k).copied().unwrap_or(0.0);
                // `arbres.wesl` ne connaît de la hauteur d'un arbre fusionné que ses mètres entiers.
                let carte = lire(&niv.cartes) * inst.echelle[2] / inst.echelle[2].floor().max(1.0);
                let couche = f32::from(niv.couches.get(k).copied().unwrap_or(0));
                m.couleurs.push(couleur(tenue, couche, carte, lire(&niv.ombres)));
                m.uv.push(niv.uv.get(k).copied().unwrap_or_default());
                // P-27 : hauteur de l'arbre (m) dans la partie entière de la phase.
                m.uv_b.push([p[2].clamp(0.0, 1.0) * souple, phase + inst.echelle[2].floor()]);
            }
            m.indices.extend(niv.indices.iter().map(|i| base + i));
        }
        m
    }
}

/// Couleur d'un sommet, lue par `arbres.wesl` : la tenue de son essence et, en alpha, sa couche de texture (moins de 128),
/// le demi-côté de sa carte de feuillage (part de la hauteur de l'arbre, 0 sans carte, sur 8 bits) et la part de lumière
/// que lui prend le houppier (sur 5 bits). Un réel de 32 bits les porte exactement, quart de couche compris.
pub fn couleur([a, b, reponse]: Tenue, couche: f32, carte: f32, ombre: f32) -> [f32; 4] {
    let carte = (carte * CARTE).round().clamp(0.0, 255.0);
    let ombre = (ombre * OMBRE).round().clamp(0.0, OMBRE);
    [a, b, reponse, couche + 128.0 * (carte + 256.0 * ombre)]
}

/// Pas du demi-côté d'une carte et de la part de lumière prise, dans [`couleur`] ; les mêmes dans `arbres.wesl`.
const CARTE: f32 = 340.0;
const OMBRE: f32 = 31.0;
/// Part de lumière prise en haut et en bas du houppier d'une silhouette, comme celui d'un modèle entier.
const OMBRES_SILHOUETTE: [f32; 2] = [0.15, 0.8];

/// S'ajoute à la couche du feuillage d'une silhouette : l'hiver, le shader y met une houppe nue entière et non les
/// rameaux d'une carte de feuillage.
const SILHOUETTE: f32 = 0.25;

/// Case de 2 m d'un point de la tile (`j * 500 + i`).
pub(crate) fn case(p: [f32; 2]) -> u32 {
    let c = |v: f32| (((v + 500.0) / CASE) as u32).min(GRID as u32 - 1);
    c(p[1]) * GRID as u32 + c(p[0])
}

/// Pose la silhouette `sil` de l'instance `inst` dans `m` : trois cartes
/// verticales croisées à 60° et une au cœur de la houppe, qui se tourne vers la caméra, à la texture du
/// feuillage, normales tournées vers l'extérieur de la houppe (elle s'éclaire
/// comme un volume) ; deux cartes croisées d'écorce pour le tronc d'une houppe
/// haute. Poids de flexion et phase comme les maillages des modèles.
fn poser_silhouette(m: &mut Maillage, inst: &Instance, sil: &Silhouette, phase: f32, tenue: Tenue) {
    let [ex, _, ez] = inst.echelle;
    let (r, bas, haut) = (sil.rayon * ex, sil.bas * ez, sil.haut * ez);
    let centre = (bas + haut) / 2.0;
    let pied = inst.pied;
    let bascule = basculer(inst.chute);
    let souple = if inst.chute.is_some() { 0.0 } else { 1.0 };
    let ombre = |z: f32| {
        let [dessus, dessous] = OMBRES_SILHOUETTE;
        dessus + (dessous - dessus) * ((haut - z) / (haut - bas).max(1e-3)).clamp(0.0, 1.0)
    };
    // Un quadrilatère : quatre coins (repère de l'arbre, pied à l'origine), couche ;
    // uv (0, 0) en haut à gauche de la couche.
    // `demi` : demi-côté (m) d'une carte repliée sur son centre.
    let mut quad = |coins: [[f32; 3]; 4], couche: u8, normales: [[f32; 3]; 4], demi: f32| {
        let base = m.positions.len() as u32;
        let feuillage = couche == sil.couche;
        let couche = f32::from(couche) + if feuillage && demi == 0.0 { SILHOUETTE } else { 0.0 };
        for (k, (p, n)) in coins.iter().zip(normales).enumerate() {
            let d = bascule(*p);
            m.positions.push([pied[0] + d[0], pied[1] + d[1], pied[2] + d[2]]);
            m.normales.push(bascule(n));
            m.couleurs.push(couleur(
                tenue,
                couche,
                demi / ez.floor().max(1.0),
                if feuillage { ombre(p[2]) } else { 0.0 },
            ));
            m.uv.push([[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]][k]);
            m.uv_b.push([(p[2] / ez.max(1e-3)).clamp(0.0, 1.0) * souple, phase + ez.floor()]);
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
        quad(coins, sil.couche, coins.map(normale), 0.0);
    }
    // Vue de haut, une carte à plat ferait une assiette.
    let coeur = [0.0, 0.0, centre + (haut - centre) * 0.25];
    quad([coeur; 4], sil.couche, [[0.0, 0.0, 1.0]; 4], r * 0.9);
    if let Some(ecorce) = sil.tronc {
        let l = (0.035 * ez).max(0.15);
        for k in 0..2 {
            let a = inst.rotation + k as f32 * std::f32::consts::FRAC_PI_2;
            let (s, c) = a.sin_cos();
            let coins = [[-c * l, -s * l, 0.0], [c * l, s * l, 0.0], [c * l, s * l, bas], [-c * l, -s * l, bas]];
            quad(coins, ecorce, coins.map(|p| unitaire([p[0], p[1], 0.0])), 0.0);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use beta1_common::geo::Pos;
    use beta1_common::nucleaire::Explosion;
    use beta1_common::protocol::Plages;
    use beta1_common::tile::relief::Nodes;

    use super::*;
    use crate::modeles_arbres::tests::fichier;

    const TILE: TileId = TileId { ix: 102, iy: 6848 };

    /// Une forêt mixte de feuillus et de conifères, et son sous-étage.
    pub fn vegetation() -> Vegetation {
        use beta1_common::catalogue::{Chute, PartEssence, SousEtage};
        let essence = |id: &str, essence, seuils| {
            let chute = Some(Chute { seuils, reponse: 0.2, encombrement: 0.7 });
            TypeEssence { id: id.into(), essence, chute }
        };
        let part = |essence, part| PartEssence { essence, part, hauteurs: [10.0, 22.0] };
        Vegetation {
            essences: vec![
                TypeEssence { id: "buisson".into(), essence: Essence::Buisson, chute: None },
                essence("conifere", Essence::Conifere, [2.25, 3.3]),
                essence("feuillu", Essence::Feuillu, [1.6, 2.0]),
            ],
            peuplements: [1, 3]
                .map(|vegetation| TypePeuplement {
                    id: format!("foret-{vegetation}"),
                    vegetation,
                    pas: 3,
                    densite: 0.72,
                    rangs: false,
                    sous_etage: Some(SousEtage { densite: 0.25, hauteurs: [3.0, 9.0] }),
                    essences: vec![part(Essence::Conifere, 0.45), part(Essence::Feuillu, 0.55)],
                })
                .to_vec(),
        }
    }

    /// La forêt mixte sur toute la tile, à plat à 10 m.
    fn foret() -> (Foret, Sol) {
        let o = vec![3u8; CELLS];
        let arbres = beta1_common::arbres::semer(TILE, &o, None, &vegetation().peuplements);
        let nodes = Nodes { side: 501, step: 2, cm: vec![1000; 501 * 501] };
        (Foret::new(TILE, arbres, Region::Atlantique), Sol::new(&nodes, Some(&o)).unwrap())
    }

    /// Souffle au sol d'une bombe de `kg` de TNT au centre de la tile.
    fn bombe(kg: f32) -> SouffleArbres {
        SouffleArbres::new(Pos { tile: TILE, local: [0.0, 0.0] }, &Explosion::chimique(kg, 0.0))
    }

    /// Rangs des arbres couchés.
    fn couches(f: &Foret) -> Vec<usize> {
        (0..f.arbres.len()).filter(|&i| f.couches[i].is_some()).collect()
    }

    #[test]
    fn la_tenue_suit_la_loi_du_catalogue() {
        let v = vegetation();
        for e in &v.essences {
            let [origine, pente, reponse] = v.tenues()[e.essence as usize];
            for (psi, duree) in [(1.0, 1.0), (1.8, 2.0), (2.6, 0.9), (4.0, 0.1), (20.0, 0.01), (30.0, 3.0)] {
                let part = (origine + pente * psi / (1.0 + reponse / duree)).clamp(0.0, 1.0);
                let voulue = e.chute.map_or(0.0, |c| c.part(psi, duree));
                assert!((part - voulue).abs() < 1e-3, "{} à {psi} psi : {part}, {voulue}", e.id);
            }
        }
        // Une essence hors du catalogue ne tombe pas.
        assert_eq!(v.tenues()[Essence::Peuplier as usize], [0.0; 3]);
    }

    #[test]
    fn une_bombe_couche_les_arbres_une_fois() {
        let (e, (mut f, sol)) = (vegetation().essences, foret());
        f.coucher(&[], &e);
        assert_eq!((f.version, f.sales.contains(&true)), (0, false));
        f.coucher(&[bombe(200.0)], &e);
        let au_sol = couches(&f);
        assert!(!au_sol.is_empty() && f.tombent.len() == au_sol.len(), "on les voit tomber");
        for &i in &au_sol {
            let (a, sens) = (&f.arbres[i], f.couches[i].unwrap());
            assert!(a.pos[0] * sens[0] + a.pos[1] * sens[1] > 0.0 && f.sales[morceau(a.pos)], "vers l'extérieur");
            // À plat : presque à l'horizontale, la cime un peu relevée.
            let angle = f.chute(i, &sol).unwrap().angle.to_degrees();
            assert!((82.0..84.0).contains(&angle), "{angle}");
        }
        assert!(f.grands().any(|(_, c)| c.is_some()) && f.grands().any(|(_, c)| c.is_none()));
        // Rien de neuf : rien à refaire.
        let version = f.version;
        (0..MORCEAUX).for_each(|k| f.dessine(k));
        assert!(f.tombent.is_empty());
        f.coucher(&[bombe(200.0)], &e);
        assert_eq!((f.version, f.sales.contains(&true)), (version, false));
        // Une autre partie : tous debout.
        f.coucher(&[], &e);
        assert!(couches(&f).is_empty() && f.sales.iter().all(|s| *s));
        assert!(!(0..CELLS as u32).any(|k| f.barre((TILE, k))));
    }

    #[test]
    fn les_arbres_abattus_avant_le_chargement_sont_au_sol() {
        let (e, (mut f, _)) = (vegetation().essences, foret());
        let souffles = vec![bombe(200.0); SOUFFLES_A_LA_FOIS + 1];
        f.coucher(&souffles, &e);
        assert!(!couches(&f).is_empty() && f.tombent.is_empty() && !f.a_jour);
        f.coucher(&souffles, &e);
        assert!(f.a_jour && f.souffles_vus == souffles.len());
        // Une explosion nucléaire : le shader les a déjà couchés.
        let mut f = foret().0;
        f.coucher(&[], &e);
        let loin = Pos { tile: TileId { ix: TILE.ix - 4, ..TILE }, local: [0.0, 0.0] };
        f.coucher(&[SouffleArbres::new(loin, &Explosion::new(300.0, 1500.0))], &e);
        assert!(couches(&f).len() > f.arbres.len() / 2 && f.tombent.is_empty());
        // Ceux du bord barrent aussi des cases de la tile voisine.
        let est = TileId { ix: TILE.ix + 1, ..TILE };
        assert!((0..CELLS as u32).any(|k| f.barre((est, k))));
    }

    #[test]
    fn le_genie_degage_les_troncs() {
        let (e, (mut f, _)) = (vegetation().essences, foret());
        f.coucher(&[bombe(500.0)], &e);
        let i = couches(&f).into_iter().find(|&i| !f.arbres[i].sous_etage).unwrap();
        let cases = barrees(TILE, &f.arbres[i], f.couches[i].unwrap(), &e);
        assert!(cases.len() > 2 && cases.iter().all(|c| f.barre(*c)));
        let eboulis = |cases: &[CaseTile]| {
            let plages = Plages::depuis(cases.iter().map(|c| c.1));
            Eboulis { etalement: None, degagees: Arc::new([(TILE, plages)].into()) }
        };
        // Une case ouverte : le passage s'y fait, l'arbre est encore là.
        f.degager(&eboulis(&cases[..1]), &e);
        assert!(!f.barre(cases[0]) && f.barre(cases[1]) && !f.degages[i]);
        // Toutes : il disparaît, et son morceau est à refaire.
        let version = f.version;
        f.sales.fill(false);
        f.degager(&eboulis(&cases), &e);
        assert!(f.degages[i] && f.version > version && f.sales[morceau(f.arbres[i].pos)]);
        assert!(!f.presents(morceau(f.arbres[i].pos)).any(|k| k == i));
    }

    #[test]
    fn un_arbre_cache_ce_qui_est_derriere() {
        let arbre = |x, hauteur, essence, sous_etage| Arbre {
            pos: [x, 0.0],
            essence,
            hauteur,
            rotation: 0.0,
            graine: 1,
            sous_etage,
        };
        let seul = |a| Foret::new(TILE, vec![a], Region::Atlantique);
        let vu = |f: &Foret, y: f32, haut: f32| !f.cache(([0.0, y], haut), ([20.0, y], 1.2));
        // Un grand arbre : son tronc, et son houppier vu de haut ; dessous, on passe à côté du tronc.
        let grand = seul(arbre(10.0, 20.0, Essence::Feuillu, false));
        assert_eq!(
            [(0.0, 1.5), (2.0, 1.5), (2.0, 16.0), (6.0, 16.0)].map(|(y, h)| vu(&grand, y, h)),
            [false, true, false, true]
        );
        // Un buisson cache dès le sol, mais pas ce qui est devant lui.
        let buisson = seul(arbre(10.0, 4.0, Essence::Buisson, false));
        assert!(!vu(&buisson, 0.6, 1.5) && !buisson.cache(([0.0, 0.6], 1.5), ([8.0, 0.6], 1.2)));
        // Couché, il ne cache plus rien.
        let mut couche = grand;
        couche.couches[0] = Some([1.0, 0.0]);
        assert!(vu(&couche, 0.0, 1.5));
    }

    #[test]
    fn un_fosse_arrache_les_arbres_au_dessus() {
        let mut f = foret().0;
        f.sales.fill(false);
        let pied = f.arbres[0].pos;
        f.arracher(|p| p == pied);
        assert!(f.degages[0] && f.sales[morceau(pied)] && f.version == 1);
        assert!(!f.presents(morceau(pied)).any(|k| k == 0));
        f.arracher(|p| p == pied);
        assert_eq!(f.version, 1, "une seule fois");
        // Sous une construction, tous ceux de la case.
        let autre = f.arbres[1].pos;
        f.defricher(&HashSet::from_iter([case(autre)]));
        assert!(f.degages[1] && f.version > 1);
    }

    #[test]
    fn un_arbre_couche_est_dessine_au_sol() {
        let modeles = Modeles::lire(&fichier(&[0, 1, 0])).unwrap();
        let (e, (mut f, sol)) = (vegetation().essences, foret());
        let i = (0..f.arbres.len()).find(|&i| !f.arbres[i].sous_etage).unwrap();
        f.couches[i] = Some([0.6, 0.8]);
        let (a, k) = (f.arbres[i], morceau(f.arbres[i].pos));
        // Lui seul dans son morceau.
        f.morceaux[k] = vec![i as u32];
        let c = f.instances(k, &sol, Palier::Proche, &modeles)[0].chute.unwrap();
        let cime = basculer(Some(c))([0.0, 0.0, a.hauteur]);
        assert!(cime[2] < 0.2 * a.hauteur && cime[0] / cime[1] > 0.74 && cime[0] / cime[1] < 0.76, "{cime:?}");
        for palier in [Palier::Moyen, Palier::Loin] {
            let m = f.mailler(k, &sol, palier, &modeles, &vegetation().tenues());
            let haut = m.positions.iter().map(|p| p[2]).fold(0.0, f32::max);
            assert!(haut < 10.0 + 0.8 * a.hauteur, "{palier:?} : {haut} m");
            assert!(m.uv_b.iter().all(|u| u[0] == 0.0), "ni le vent ni le souffle ne le bougent");
            assert!(m.normales.iter().all(|n| (n[0].hypot(n[1]).hypot(n[2]) - 1.0).abs() < 1e-3));
            let tenue = vegetation().tenues()[a.essence as usize];
            assert!(m.couleurs.iter().all(|c| c[..3] == tenue));
        }
        assert!(!barrees(TILE, &a, c.sens, &e).is_empty());
    }

    /// Ce que relit `arbres.wesl` : la couche et son quart, la carte, l'ombre.
    #[test]
    fn la_couleur_porte_la_carte_et_son_ombre() {
        let relire = |a: f32| {
            let code = a as u32;
            ((code & 127) as f32 + a.fract(), (code >> 7 & 255) as f32 / CARTE, (code >> 15) as f32 / OMBRE)
        };
        for (couche, carte, ombre) in [(0.0, 0.0, 0.0), (127.0 + SILHOUETTE, 0.75, 1.0), (48.0, 0.023, 0.3)] {
            let (c, t, o) = relire(couleur([0.0; 3], couche, carte, ombre)[3]);
            assert!(c == couche && (t - carte).abs() < 0.002 && (o - ombre).abs() < 0.02, "{c} {t} {o}");
        }
        let shader = include_str!("shaders/arbres.wesl");
        assert!(shader.contains(&format!("/ {CARTE:.1}")) && shader.contains(&format!("/ {OMBRE:.1}")));
    }

    #[test]
    fn morceaux_paliers_et_maillage() {
        assert_eq!(morceau([-499.0, -499.0]), 0);
        assert_eq!(morceau([499.0, 499.0]), MORCEAUX - 1);
        assert_eq!(morceau([-100.0, 300.0]), 6 * 8 + 3);
        assert_eq!(centre_morceau(0), [-437.5, -437.5]);
        assert_eq!(morceau(centre_morceau(37)), 37);
        let modeles = Modeles::lire(&fichier(&[0, 1, 0])).unwrap();
        let ((f, sol), tenues) = (foret(), vegetation().tenues());
        assert_eq!(f.morceaux.iter().map(Vec::len).sum::<usize>(), f.arbres.len());
        let k = 20;
        let n = f.morceaux[k].len();
        let dominants = f.morceaux[k].iter().filter(|&&i| !f.arbres[i as usize].sous_etage).count();
        // De près : une instance par arbre, modèle complet pour les dominants.
        let inst = f.instances(k, &sol, Palier::Proche, &modeles);
        assert!(
            f.instances(k, &sol, Palier::Pres, &modeles).iter().all(|i| i.niveau == 1),
            "plus loin, tous simplifiés"
        );
        assert_eq!(inst.len(), n);
        assert_eq!(inst.iter().filter(|i| i.niveau == 0).count(), dominants);
        assert!(inst.iter().all(|i| (i.pied[2] - 9.8).abs() < 1e-3 && i.echelle[2] >= 3.0));
        // Moyen : niveau 2 (4 triangles ici) des dominants seuls, sans le sous-étage
        // (dessiné de près seulement) ; loin : silhouettes (8) des dominants.
        assert!(n > dominants, "le morceau a un sous-étage");
        let moyen = f.mailler(k, &sol, Palier::Moyen, &modeles, &tenues);
        let loin = f.mailler(k, &sol, Palier::Loin, &modeles, &tenues);
        assert_eq!(moyen.indices.len() / 3, dominants * 4);
        assert_eq!(loin.indices.len() / 3, dominants * 8);
        // Horizon : un dominant sur cinq environ, plus large, aussi haut.
        let horizon = f.mailler(k, &sol, Palier::Horizon, &modeles, &tenues);
        let gardes = horizon.indices.len() / 3 / 8;
        assert_eq!(horizon.indices.len() % 24, 0);
        let part = gardes as f32 / dominants as f32;
        assert!((0.12..0.28).contains(&part), "{gardes} sur {dominants}");
        let haut_h = horizon.positions.iter().map(|p| p[2]).fold(0.0, f32::max);
        assert!(haut_h <= 32.0, "{haut_h}");
        // Sol à 10 m : pieds au sol, poids de flexion 0 en bas et 1 à la cime.
        assert!(moyen.positions.iter().all(|p| p[2] >= 9.7));
        assert!(moyen.uv_b.iter().all(|u| (0.0..=1.0).contains(&u[0]) && (0.0..1.0).contains(&u[1].fract())));
        assert!(moyen.uv_b.iter().any(|u| u[0] == 1.0));
        assert_eq!(moyen.positions.len(), moyen.normales.len());
        assert_eq!(moyen.positions.len(), moyen.couleurs.len());
        assert_eq!(moyen.positions.len(), moyen.uv.len());
        // Couche de texture en alpha : écorce (0) au tronc, feuillage (1) à la cime.
        assert!(moyen.couleurs.iter().all(|c| c[3] == 0.0 || c[3] == 1.0));
        assert!(moyen.couleurs.iter().any(|c| c[3] == 1.0));
        // Un quart de plus au feuillage d'une silhouette : sa houppe nue l'hiver ; la même couche au shader.
        // Sa quatrième carte se tourne vers la caméra : c'est une carte de feuillage comme les autres, repliée sur son centre.
        for q in loin.couleurs.as_chunks::<4>().0.chunks(4) {
            let couches = [0, 1, 2, 3].map(|k| q[k][0][3] % 128.0);
            assert_eq!(couches, [1.0 + SILHOUETTE, 1.0 + SILHOUETTE, 1.0 + SILHOUETTE, 1.0]);
            assert!(q[2][0][3] % 32_768.0 < 128.0 && q[3][0][3] % 32_768.0 >= 128.0, "seule la quatrième a une taille");
        }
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
