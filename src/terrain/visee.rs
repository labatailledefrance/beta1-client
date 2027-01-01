//! Désigner un bâtiment (D-04) : celui que le regard rencontre d'abord, façade ou toit. Le point du sol sous le curseur est
//! derrière lui dès que la caméra n'est plus à la verticale. Et ce qu'on sait de lui, pour sa fiche.

use beta1_common::affichage::Affichage;
use beta1_common::geo::{Pos, TileId};
use beta1_common::piste::tiles_autour;
use beta1_common::protocol::BATIMENT_EFFONDRE;
use beta1_common::tile::sections::Building;

use super::{Terrain, Tuile, bati, dedans};
use crate::state::ClientState;

/// Hauteur au-dessus du point visé (m) d'où l'on cherche : aucun bâtiment n'y monte, à quelques tours près.
const PLUS_HAUT: f32 = 120.0;
/// Hauteur des gravats d'un bâtiment effondré (m).
const GRAVATS: f32 = 2.0;
/// Deux places à moins de cela (m) sont celles du même lieu : l'arrondi des tiles et de la carte.
const MEME_PLACE: f32 = 2.0;

/// Un bâtiment d'une tile chargée.
pub(crate) struct Connu<'a> {
    pub b: &'a Building,
    /// Son rang dans la section de la tile : celui de ses dégâts et de ses feux.
    pub rang: usize,
    /// Ce qu'il est, et le bâtiment type de l'encyclopédie qui lui ressemble ; `None` : style du pays pas encore reçu.
    pub genre: Option<(&'static str, &'static str)>,
    pub mairie: bool,
    /// Sa hauteur, connue ou supposée (m).
    pub hauteur: f32,
    pub centre: Pos,
    /// Place du lieu à occuper qu'il sert.
    lieu: Option<Pos>,
    tile: TileId,
}

impl Connu<'_> {
    /// `p` est dans son emprise.
    pub fn contient(&self, p: Pos) -> bool {
        contient(self.b, Pos { tile: self.tile, local: [0.0; 2] }.vector_to(p))
    }

    /// Le lieu placé en `p` est le sien : celui qu'il sert, sinon un lieu de son emprise.
    pub fn est_le_lieu(&self, p: Pos) -> bool {
        self.lieu.map_or_else(|| self.contient(p), |l| l.distance(p) <= MEME_PLACE)
    }
}

fn contient(b: &Building, q: [f32; 2]) -> bool {
    b.polygons.iter().filter_map(|x| x.first()).any(|anneau| dedans(anneau, q))
}

/// Le regard, dans le repère d'une tile : où il passe à [`PLUS_HAUT`] (au plus tôt, à l'œil), où il touche le sol, et ses
/// altitudes à ces deux points (m).
#[derive(Debug, Clone, Copy)]
struct Regard {
    de: [f32; 2],
    a: [f32; 2],
    haut: f32,
    bas: f32,
}

impl Regard {
    /// De l'œil en `oeil`, d'altitude `z`, au point `p` du sol, d'altitude `bas`.
    fn new(tile: TileId, (oeil, z): (Pos, f32), p: Pos, bas: f32) -> Regard {
        let coin = Pos { tile, local: [0.0; 2] };
        let (oeil, a) = (coin.vector_to(oeil), coin.vector_to(p));
        let part = if z - bas > PLUS_HAUT { 1.0 - PLUS_HAUT / (z - bas) } else { 0.0 };
        let de = [oeil[0] + (a[0] - oeil[0]) * part, oeil[1] + (a[1] - oeil[1]) * part];
        Regard { de, a, haut: z + (bas - z) * part, bas }
    }

    /// Distance de `c` au trajet, vu de dessus (m).
    fn ecart(&self, c: [f32; 2]) -> f32 {
        let (u, v) = ([self.a[0] - self.de[0], self.a[1] - self.de[1]], [c[0] - self.de[0], c[1] - self.de[1]]);
        let l = u[0] * u[0] + u[1] * u[1];
        let s = if l > 0.0 { ((u[0] * v[0] + u[1] * v[1]) / l).clamp(0.0, 1.0) } else { 0.0 };
        (v[0] - s * u[0]).hypot(v[1] - s * u[1])
    }

    /// Part du trajet (0 à 1) où il coupe l'arête de `p` à `q`.
    fn coupe(&self, p: [f32; 2], q: [f32; 2]) -> Option<f32> {
        let (u, v) = ([self.a[0] - self.de[0], self.a[1] - self.de[1]], [q[0] - p[0], q[1] - p[1]]);
        let croix = u[0] * v[1] - u[1] * v[0];
        let w = [p[0] - self.de[0], p[1] - self.de[1]];
        let (s, t) = ((w[0] * v[1] - w[1] * v[0]) / croix, (w[0] * u[1] - w[1] * u[0]) / croix);
        (croix != 0.0 && (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t)).then_some(s)
    }

    /// Part du trajet où il touche un volume d'emprise `anneau` dont le dessus est à l'altitude `dessus` ; `None` : il passe
    /// à côté, ou au-dessus.
    fn touche(&self, anneau: &[[f32; 2]], dessus: f32) -> Option<f32> {
        let aretes = anneau.iter().zip(anneau.iter().cycle().skip(1));
        let coupes: Vec<f32> = aretes.filter_map(|(p, q)| self.coupe(*p, *q)).collect();
        let entree = if dedans(anneau, self.de) { Some(0.0) } else { coupes.iter().copied().reduce(f32::min) }?;
        let sortie = if dedans(anneau, self.a) { Some(1.0) } else { coupes.iter().copied().reduce(f32::max) }?;
        let descente = self.haut - self.bas;
        let sous_le_toit = if self.haut <= dessus { 0.0 } else { (self.haut - dessus) / descente };
        let s = entree.max(sous_le_toit);
        (s <= sortie).then_some(s)
    }
}

impl Terrain {
    /// Bâtiment que le regard rencontre d'abord, de l'`oeil` (où il est, son altitude) au point `p` du sol : sa tile et son
    /// identifiant, puis à quelle hauteur au-dessus de `p` il le touche (m). Sans œil, celui dont l'emprise est sous `p`.
    pub(crate) fn batiment_regarde(
        &self,
        state: &ClientState,
        oeil: Option<(Pos, f32)>,
        p: Pos,
    ) -> Option<((TileId, u64), f32)> {
        let sous = || self.batiment_vise(p).map(|(t, b)| ((t, b.id), 0.0));
        let Some((oeil, bas)) = oeil.zip(self.altitude(p)).filter(|((_, z), bas)| z > bas) else { return sous() };
        // Le regard descend : le premier touché l'est au plus haut.
        let mut premier: Option<((TileId, u64), f32)> = None;
        for t in tiles_autour(p.tile) {
            let Some(Tuile::Prete { sol, bati: Some(bati), .. }) = self.tiles.get(&t) else { continue };
            let regard = Regard::new(t, oeil, p, bas);
            let degats = state.degats.get(&t);
            for (i, (b, place)) in bati.bats.iter().zip(&bati.portees).enumerate() {
                if regard.ecart(place.centre) > place.rayon {
                    continue;
                }
                let effondre = degats.and_then(|v| v.get(i)) == Some(&BATIMENT_EFFONDRE);
                let hauteur = if effondre { GRAVATS } else { bati.repli.hauteur(b) };
                let dessus = sol.altitude(place.centre) + hauteur;
                let anneaux = b.polygons.iter().filter_map(|x| x.first());
                let touche = anneaux.filter_map(|r| regard.touche(r, dessus)).reduce(f32::min);
                let h = touche.map(|s| (regard.haut - regard.bas) * (1.0 - s));
                if let Some(h) = h.filter(|h| premier.is_none_or(|x| *h > x.1)) {
                    premier = Some(((t, b.id), h));
                }
            }
        }
        // Le sol visé est sur une emprise plus haute que son toit supposé : c'est quand même elle.
        premier.or_else(sous)
    }

    /// Un arbre debout cache à l'œil (où il est, à quelle hauteur au-dessus du sol) quelqu'un qui se tient en `p`.
    pub(crate) fn arbre_devant(&self, (oeil, haut): (Pos, f32), p: Pos) -> bool {
        const POITRINE: f32 = 1.2;
        let autre = (oeil.tile != p.tile).then_some(oeil.tile);
        [Some(p.tile), autre].into_iter().flatten().any(|t| {
            let coin = Pos { tile: t, local: [0.0; 2] };
            self.foret(t).is_some_and(|f| f.cache((coin.vector_to(oeil), haut), (coin.vector_to(p), POITRINE)))
        })
    }

    /// Le bâtiment `id` de la tile `t`, si elle est chargée ; `a` : l'affichage du serveur, pour le style du pays.
    pub(crate) fn batiment_connu(&self, t: TileId, id: u64, a: Option<&Affichage>) -> Option<Connu<'_>> {
        let Some(Tuile::Prete { sol, bati: Some(bati), departement, .. }) = self.tiles.get(&t) else { return None };
        let rang = bati.bats.iter().position(|b| b.id == id)?;
        let style = a.map(|a| a.style(bati::nom(self.paquets.as_ref(), *departement)));
        let genre = style.and_then(|s| bati.genre(rang as u32, sol, s));
        let b = &bati.bats[rang];
        Some(Connu {
            b,
            rang,
            genre,
            mairie: bati.est_mairie(rang as u32),
            hauteur: bati.repli.hauteur(b),
            centre: Pos { tile: t, local: bati.portees[rang].centre }.normalized(),
            lieu: bati.lieu(rang as u32).map(|local| Pos { tile: t, local }),
            tile: t,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TILE: TileId = TileId { ix: 147, iy: 6829 };
    /// Une maison de 10 m sur 10, au nord-est du coin de la tile.
    const MAISON: [[f32; 2]; 4] = [[10.0, 10.0], [20.0, 10.0], [20.0, 20.0], [10.0, 20.0]];

    /// Regarde le point `a`, au sol, de l'œil en `de`, à 100 m de haut.
    fn regard(de: [f32; 2], a: [f32; 2]) -> Regard {
        let p = |local| Pos { tile: TILE, local };
        Regard::new(TILE, (p(de), 100.0), p(a), 0.0)
    }

    #[test]
    fn la_facade_se_touche_avant_le_sol_derriere() {
        // À 45°, le regard touche le sol 6 m derrière une maison de 8 m : c'est elle qu'on voit sous le curseur.
        let r = regard([15.0, -74.0], [15.0, 26.0]);
        assert!(!dedans(&MAISON, [15.0, 26.0]));
        let s = r.touche(&MAISON, 8.0).unwrap();
        assert!((s - 0.92).abs() < 1e-3, "au toit, à 8 m du sol : {s}");
        // Plus loin derrière, il passe au-dessus ; à côté, il la manque.
        assert_eq!(regard([15.0, -71.0], [15.0, 29.0]).touche(&MAISON, 8.0), None);
        assert_eq!(regard([25.0, -74.0], [25.0, 26.0]).touche(&MAISON, 8.0), None);
        // Devant elle, le sol est devant elle.
        assert_eq!(regard([15.0, -92.0], [15.0, 8.0]).touche(&MAISON, 8.0), None);
    }

    /// Cliquer le bâtiment d'un lieu, c'est cliquer le lieu, même si sa place est à côté (D-04).
    #[test]
    fn un_batiment_connait_le_lieu_qu_il_sert() {
        use super::super::essais::tile_en;
        use crate::batiments::tests::{bat, rect};
        use crate::batiments::{Bati, LieuDit, Vocation};
        let id = tile_en(146);
        let place = |local| Pos { tile: id, local };
        // Commerce et services : un lieu ne prend pas une maison voisine.
        let hangar = |n, x| Building { usage1: 3, ..bat(n, rect(x, 0.0, 20.0, 12.0)) };
        let mut d = super::super::decodage::tests::decodee(id);
        let port = LieuDit { vocation: Vocation::Port, pos: [45.0, 40.0] };
        d.bati = Some(Bati::new(vec![hangar(1, 40.0), hangar(2, 200.0)]).avec_lieux(&[], &[port]));
        let mut t = Terrain::default();
        t.tiles.insert(id, Tuile::prete(d, 0));
        let [capitainerie, autre] = [1, 2].map(|n| t.batiment_connu(id, n, None).unwrap());
        assert!(capitainerie.est_le_lieu(place([45.0, 40.0])) && !capitainerie.contient(place([45.0, 40.0])));
        assert!(!capitainerie.est_le_lieu(place([50.0, 6.0])), "un autre lieu, dans son emprise");
        assert!(autre.est_le_lieu(place([210.0, 6.0])) && !autre.est_le_lieu(place([45.0, 40.0])));
    }

    #[test]
    fn a_la_verticale_c_est_l_emprise() {
        let r = regard([15.0, 15.0], [15.0, 15.0]);
        assert!(r.touche(&MAISON, 8.0).is_some());
        assert_eq!(regard([5.0, 5.0], [5.0, 5.0]).touche(&MAISON, 8.0), None);
        assert!(r.ecart([15.0, 18.0]) - 3.0 < 1e-3);
    }

    #[test]
    fn de_tres_haut_on_ne_cherche_que_pres_du_sol() {
        let p = |local| Pos { tile: TILE, local };
        let r = Regard::new(TILE, (p([0.0, -2400.0]), 2400.0), p([0.0, 0.0]), 0.0);
        assert!((r.haut - PLUS_HAUT).abs() < 0.1 && (r.de[1] + PLUS_HAUT).abs() < 0.1, "{r:?}");
    }
}
