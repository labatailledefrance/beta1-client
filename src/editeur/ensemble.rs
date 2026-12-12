//! Opérations sur plusieurs objets à la fois (logique pure) : centre d'une sélection,
//! rotation autour de lui, copier-coller, et centres d'une pose à la chaîne.
//!
//! Une copie garde la disposition des objets autour de leur centre, comme un gabarit
//! (un « template ») qu'on réapplique ailleurs : les écarts sont en mètres dans la
//! projection, le collage les repose autour du point visé.

use beta1_common::emprise::Emprise;
use beta1_common::geo::Pos;

use super::document::{Detail, Lieu, Objet};

/// Éléments d'une chaîne au plus, le premier compris : un glisser trop long ne pose pas
/// des milliers d'éléments par mégarde.
pub const CHAINE_MAX: usize = 200;

/// Objet du presse-papiers : écart (m, est et nord) au centre de la copie, cap (degrés,
/// 0 = nord, sens horaire) et ce qui le distingue.
#[derive(Debug, Clone, PartialEq)]
pub struct Copie {
    pub ecart: [f64; 2],
    pub cap: f64,
    pub detail: Detail,
}

/// Centre (moyenne) des lieux de la zone du premier ; `None` sans lieu.
pub fn centre(lieux: &[Lieu]) -> Option<Lieu> {
    let premier = lieux.first()?;
    let meme: Vec<&Lieu> = lieux.iter().filter(|l| l.zone == premier.zone).collect();
    let n = meme.len() as f64;
    Some(Lieu {
        zone: premier.zone,
        x: meme.iter().map(|l| l.x).sum::<f64>() / n,
        y: meme.iter().map(|l| l.y).sum::<f64>() / n,
    })
}

/// `l` tourné autour de `c` de `degres` dans le sens horaire (le sens des caps).
pub fn tourner_autour(l: Lieu, c: Lieu, degres: f64) -> Lieu {
    let (s, co) = degres.to_radians().sin_cos();
    let (dx, dy) = (l.x - c.x, l.y - c.y);
    Lieu { zone: l.zone, x: c.x + dx * co + dy * s, y: c.y - dx * s + dy * co }
}

/// Niveau d'un objet : celui d'une construction, 0 pour les autres.
fn niveau(d: &Detail) -> u8 {
    match d {
        Detail::Construction { niveau, .. } => *niveau,
        _ => 0,
    }
}

/// Copie des objets autour de leur centre (ceux d'une autre zone que le premier sont
/// laissés) ; les éléments du bas d'abord, pour qu'au collage chaque élément empilé
/// vienne après celui du dessous, comme le serveur le demande.
pub fn copier(objets: &[&Objet]) -> Vec<Copie> {
    let lieux: Vec<Lieu> = objets.iter().map(|o| o.lieu).collect();
    let Some(c) = centre(&lieux) else { return Vec::new() };
    let mut copies: Vec<Copie> = objets
        .iter()
        .filter(|o| o.lieu.zone == c.zone)
        .map(|o| Copie { ecart: [o.lieu.x - c.x, o.lieu.y - c.y], cap: o.cap, detail: o.detail.clone() })
        .collect();
    copies.sort_by_key(|k| niveau(&k.detail));
    copies
}

/// Objets d'une copie reposés autour de `centre` : lieu, cap, ce qui les distingue. Un
/// navire collé n'a pas de nom (les noms sont uniques) et rien n'est collé à bord : chaque
/// objet est posé là où il tombe.
pub fn coller(copies: &[Copie], centre: Lieu) -> Vec<(Lieu, f64, Detail)> {
    copies
        .iter()
        .map(|k| {
            let lieu = Lieu { zone: centre.zone, x: centre.x + k.ecart[0], y: centre.y + k.ecart[1] };
            let mut d = k.detail.clone();
            match &mut d {
                Detail::Navire { nom, a_bord, .. } => (*nom, *a_bord) = (None, None),
                Detail::Groupe { a_bord, .. } => *a_bord = None,
                _ => {}
            }
            (lieu, k.cap, d)
        })
        .collect()
}

/// Centres d'une chaîne d'éléments de `longueur` × `largeur` (m) au cap `cap` (1/256 de
/// tour depuis l'est), du `premier` vers `vers` : bout à bout le long de l'axe de
/// l'élément, ou flanc contre flanc en travers, selon l'axe le plus proche du glisser.
/// Le premier en tête ; [`CHAINE_MAX`] éléments au plus.
pub fn chaine(premier: Pos, cap: u8, longueur: f32, largeur: f32, vers: Pos) -> Vec<Pos> {
    let [ax, ay] = Emprise::new(premier, cap, longueur, largeur).axe;
    let d = premier.vector_to(vers);
    let (le_long, en_travers) = (d[0] * ax + d[1] * ay, -d[0] * ay + d[1] * ax);
    let (dir, pas, distance) = if le_long.abs() >= en_travers.abs() {
        ([ax, ay], longueur, le_long)
    } else {
        ([-ay, ax], largeur, en_travers)
    };
    if pas <= 0.0 {
        return vec![premier];
    }
    let n = ((distance.abs() / pas).round() as usize).min(CHAINE_MAX - 1);
    let s = distance.signum();
    (0..=n).map(|k| premier.offset([dir[0] * pas * s * k as f32, dir[1] * pas * s * k as f32])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editeur::document::{Genre, Id};
    use beta1_common::geo::TileId;

    const ORIGINE: Pos = Pos { tile: TileId { ix: 396, iy: 6931 }, local: [0.0, 0.0] };

    fn objet(rang: usize, x: f64, y: f64, cap: f64, niveau: u8) -> Objet {
        Objet {
            id: Id { genre: Genre::Construction, rang },
            lieu: Lieu { zone: 0, x, y },
            cap,
            detail: Detail::Construction { genre: "hesco".to_owned(), niveau },
        }
    }

    fn proche(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn centre_et_rotation() {
        let c = centre(&[Lieu { zone: 0, x: 0.0, y: 0.0 }, Lieu { zone: 0, x: 10.0, y: 4.0 }]).unwrap();
        assert_eq!((c.x, c.y), (5.0, 2.0));
        assert!(centre(&[]).is_none());
        // Un quart de tour dans le sens horaire : le nord passe à l'est.
        let l = tourner_autour(Lieu { zone: 0, x: 5.0, y: 12.0 }, c, 90.0);
        assert!(proche(l.x, 15.0) && proche(l.y, 2.0), "{l:?}");
    }

    #[test]
    fn copier_puis_coller_garde_la_disposition() {
        // Un élément empilé avant celui du dessous : la copie remet le dessous d'abord.
        let dessus = objet(0, 100.0, 200.0, 45.0, 1);
        let dessous = objet(1, 100.0, 200.0, 45.0, 0);
        let voisin = objet(2, 102.0, 200.0, 45.0, 0);
        let copies = copier(&[&dessus, &dessous, &voisin]);
        assert_eq!(copies.iter().map(|k| niveau(&k.detail)).collect::<Vec<_>>(), [0, 0, 1]);
        let collees = coller(&copies, Lieu { zone: 0, x: 1000.0, y: 2000.0 });
        let xs: Vec<f64> = collees.iter().map(|(l, _, _)| l.x).collect();
        // Centre (100,67 ; 200) : les écarts sont gardés autour du point visé.
        assert!(proche(xs[1] - xs[0], 2.0) && proche(xs[2], xs[0]), "{xs:?}");
        assert!(collees.iter().all(|(l, cap, _)| proche(l.y, 2000.0) && *cap == 45.0));
    }

    #[test]
    fn chaine_bout_a_bout_et_en_travers() {
        // Cap 0 : l'axe de l'élément va vers l'est. Glisser de 5 m vers l'est : 1,8 m par élément.
        let bout = chaine(ORIGINE, 0, 1.8, 0.86, ORIGINE.offset([5.0, 0.3]));
        assert_eq!(bout.len(), 4);
        assert!((ORIGINE.distance(bout[3]) - 5.4).abs() < 1e-3);
        // Vers le sud : flanc contre flanc, 0,86 m par élément.
        let travers = chaine(ORIGINE, 0, 1.8, 0.86, ORIGINE.offset([0.2, -2.0]));
        assert_eq!(travers.len(), 3);
        assert!((travers[2].local[1] - -1.72).abs() < 1e-3 && travers[2].local[0].abs() < 1e-3);
        // En diagonale (cap 32 : nord-est), les éléments se touchent sans se recouvrir.
        let diag = chaine(ORIGINE, 32, 1.18, 1.18, ORIGINE.offset([10.0, 10.0]));
        assert!((diag[0].distance(diag[1]) - 1.18).abs() < 1e-3);
        // Sur place : le premier seul ; trop loin : borné.
        assert_eq!(chaine(ORIGINE, 0, 1.8, 0.86, ORIGINE).len(), 1);
        assert_eq!(chaine(ORIGINE, 0, 1.0, 1.0, ORIGINE.offset([400.0, 0.0])).len(), CHAINE_MAX);
    }
}
