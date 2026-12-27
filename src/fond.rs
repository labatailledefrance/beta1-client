//! Scène du fond du menu principal (F-04, 2026-12-12) : la batterie de CAESAR de la pointe
//! est d'Ouessant, qui tire sans fin vers la presqu'île de Roscanvel, et un feu de lande qui
//! ne s'éteint pas. Ni serveur ni simulation : des messages du protocole, fabriqués ici et
//! passés à l'état du client comme ceux d'une partie ; le catalogue et l'affichage (types,
//! modèles) viennent du serveur par `GET /catalogue`. Logique pure, testée en natif.
//!
//! Épilepsie (WCAG 2.3.1, C-08) : on voit ce fond au premier lancement, avant d'avoir pu
//! ouvrir les options. Il reste donc **toujours** sous trois éclairs par seconde, mode
//! épilepsie pris ou non : une pièce toutes les [`ECART`] secondes au plus, deux départs de
//! coup au plus dans toute seconde. Avec le mode, les coups s'espacent ([`ECART_DOUX`]) et
//! les départs perdent leur éclair (`explosions`).

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{Attelage, Ecarts, EtatVehicule, FeuTile, Plages, ServerMessage, TirVue, UniteVue};
use beta1_common::tile::sections::GRID;

/// Pièces de la batterie, Lambert-93 (m) : celles du scénario `roscanvel`.
pub const PIECES: [(f64, f64); 4] =
    [(106_900.0, 6_848_370.0), (106_930.0, 6_848_330.0), (106_960.0, 6_848_290.0), (106_990.0, 6_848_250.0)];
/// Cap des pièces (degrés, 0 = nord, sens horaire), celui du scénario : vers Roscanvel.
pub const CAP: f64 = 120.0;
/// Temps entre deux salves (s).
pub const SALVE: f32 = 9.0;
/// Temps entre les coups de deux pièces d'une salve (s) : au moins 0,5 s, pour que deux
/// départs au plus tombent dans une même seconde.
pub const ECART: f32 = 0.6;
/// Le même, en mode épilepsie (s) : un départ par seconde au plus.
pub const ECART_DOUX: f32 = 1.5;
/// Feu de lande, Lambert-93 (m) : son centre, à gauche des boutons dans la vue du menu
/// (`app::VUE_MENU` : la caméra regarde vers le sud), et son étendue (m) le long des axes.
pub const FEU: (f64, f64) = (107_003.0, 6_848_278.0);
pub const ETENDUE_FEU: (f32, f32) = (18.0, 10.0);
/// Numéro de la première pièce (les numéros des unités du fond).
const PREMIER: u32 = 1;
/// Distance du point visé, au cap de la pièce (m), comme le serveur pour un départ de coup.
const VISE: f32 = 100.0;
/// Côté d'une case du feu (m).
const CASE: f32 = 2.0;

/// Position d'un point Lambert-93 (m), dans la zone de la métropole.
pub fn pos(x: f64, y: f64) -> Pos {
    let (ix, iy) = ((x / 1000.0).floor(), (y / 1000.0).floor());
    Pos {
        tile: TileId { ix: ix as i32, iy: iy as i32 },
        local: [(x - ix * 1000.0 - 500.0) as f32, (y - iy * 1000.0 - 500.0) as f32],
    }
}

/// Les pièces, telles qu'un serveur les enverrait : un CAESAR chacune, au cap de la batterie ;
/// vide si le catalogue n'a pas de `caesar`.
pub fn pieces(c: &Catalogue) -> Vec<UniteVue> {
    let Some(genre) = c.unites().iter().position(|u| u.id == "caesar") else { return Vec::new() };
    let cap = beta1_common::catalogue::cap_scenario(CAP);
    PIECES
        .iter()
        .enumerate()
        .map(|(k, &(x, y))| UniteVue {
            numero: PREMIER + k as u32,
            genre: genre as u16,
            pos: pos(x, y),
            cap,
            drapeaux: 0,
            but: None,
            vehicule: Some(EtatVehicule {
                carburant: 255,
                passagers: 0,
                perte: 0,
                attelage: Attelage::Libre,
                sans_conducteur: false,
            }),
            munitions: [Some(255), None, None, None],
            secondee: false,
            tourelle: None,
            sante: None,
            tache: Default::default(),
        })
        .collect()
}

/// Pièces qui tirent entre `t0` (exclu) et `t1` (inclus), secondes depuis le début de la
/// scène : rangs dans [`PIECES`]. Chaque salve commence par la première pièce, une pièce
/// toutes les `ecart` secondes ([`ECART`], ou [`ECART_DOUX`] en mode épilepsie) ; la première
/// salve part à `ecart`.
pub fn coups(t0: f32, t1: f32, ecart: f32) -> Vec<usize> {
    let mut v = Vec::new();
    if t1 <= t0 {
        return v;
    }
    let premiere = ((t0 / SALVE).floor() as i64).max(0);
    let derniere = (t1 / SALVE).floor() as i64;
    for s in premiere..=derniere {
        for k in 0..PIECES.len() {
            let t = s as f32 * SALVE + (k + 1) as f32 * ecart;
            if t > t0 && t <= t1 {
                v.push(k);
            }
        }
    }
    v
}

/// Départ du coup de la pièce `k` : de la pièce vers son cap, à [`VISE`] mètres, avec la
/// première munition de l'arme `canon-155` (rien sans elle au catalogue).
pub fn tir(c: &Catalogue, k: usize) -> Option<TirVue> {
    let arme = c.armes().iter().position(|a| a.id == "canon-155")?;
    let (x, y) = PIECES.get(k)?;
    let de = pos(*x, *y);
    let a = CAP.to_radians();
    let vers = de.offset([(a.sin() as f32) * VISE, (a.cos() as f32) * VISE]);
    TirVue::new(de, 0.0, vers, false, arme as u16, 0)
}

/// Message des unités d'un instant : les pièces, et les départs de coup de cet instant.
pub fn unites(tick: u64, pieces: &[UniteVue], tirs: Vec<TirVue>) -> ServerMessage {
    ServerMessage::Unites {
        tick,
        unites: Ecarts::entiers(pieces),
        aeronefs: Ecarts::default(),
        navires: Ecarts::default(),
        trains: Ecarts::default(),
        tirs,
        explosions: Vec::new(),
        munitions: Vec::new(),
        plateformes: Vec::new(),
        batiments: None,
    }
}

/// Le feu de lande : les cases de 2 m de son étendue, en feu, dans sa tile ; `eteint` : la
/// même tile sans feu (pour l'effacer en quittant le menu).
pub fn feu(tick: u64, eteint: bool) -> ServerMessage {
    let centre = pos(FEU.0, FEU.1);
    let case = |v: f32| (((v + 500.0) / CASE).floor().max(0.0) as u32).min(GRID as u32 - 1);
    let (i0, i1) = (case(centre.local[0] - ETENDUE_FEU.0 / 2.0), case(centre.local[0] + ETENDUE_FEU.0 / 2.0));
    let (j0, j1) = (case(centre.local[1] - ETENDUE_FEU.1 / 2.0), case(centre.local[1] + ETENDUE_FEU.1 / 2.0));
    let cases = (j0..=j1).flat_map(|j| (i0..=i1).map(move |i| j * GRID as u32 + i));
    let en_feu = if eteint { Plages::default() } else { Plages::depuis(cases) };
    let rien = Plages::default;
    let tile = FeuTile {
        tile: centre.tile,
        en_feu,
        brulees: rien(),
        mouillees: rien(),
        retardant: rien(),
        objets: Vec::new(),
    };
    ServerMessage::Feux { tick, tiles: vec![tile] }
}

/// Le catalogue et l'affichage d'une réponse de `GET /catalogue` : [`MAGIQUE`], puis chacun
/// précédé de sa taille (u32, petit-boutiste) ; `None` si elle ne se lit pas.
pub fn lire_catalogue(octets: &[u8]) -> Option<(&[u8], &[u8])> {
    let reste = octets.strip_prefix(MAGIQUE)?;
    let morceau = |r: &[u8]| -> Option<(usize, usize)> {
        let n = u32::from_le_bytes(r.get(..4)?.try_into().ok()?) as usize;
        (r.len() >= 4 + n).then_some((4, 4 + n))
    };
    let (a, b) = morceau(reste)?;
    let (catalogue, reste) = (&reste[a..b], &reste[b..]);
    let (c, d) = morceau(reste)?;
    (d == reste.len()).then_some((catalogue, &reste[c..d]))
}

/// Début d'une réponse de `GET /catalogue` (beta1-server, `MAGIQUE_CATALOGUE`).
pub const MAGIQUE: &[u8; 8] = b"LBDFCATA";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn salves_regulieres() {
        // Toute la scène en petits pas : chaque pièce tire une fois par salve, dans l'ordre.
        let mut tous = Vec::new();
        let mut t = 0.0;
        while t < 3.0 * SALVE {
            tous.extend(coups(t, t + 0.05, ECART).into_iter().map(|k| (k, t)));
            t += 0.05;
        }
        assert_eq!(tous.len(), 3 * PIECES.len());
        assert_eq!(tous.iter().take(4).map(|x| x.0).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert!(coups(5.0, 5.0, ECART).is_empty() && coups(2.0, 1.0, ECART).is_empty());
        // Un grand pas (image lente) ne perd ni ne double aucun coup.
        assert_eq!(coups(0.0, 2.0 * SALVE, ECART).len(), 2 * PIECES.len());
        assert_eq!(coups(0.0, 2.0 * SALVE, ECART_DOUX).len(), 2 * PIECES.len());
    }

    #[test]
    fn toujours_sous_trois_eclairs_par_seconde() {
        // WCAG 2.3.1 : dans toute fenêtre d'une seconde, moins de trois départs de coup ;
        // un seul en mode épilepsie. Fenêtres glissantes au centième, sur trois salves.
        for (ecart, max) in [(ECART, 2), (ECART_DOUX, 1)] {
            let mut t = 0.0;
            while t < 3.0 * SALVE {
                let n = coups(t, t + 1.0, ecart).len();
                assert!(n <= max, "{n} départs entre {t} et {} s (écart {ecart})", t + 1.0);
                t += 0.01;
            }
            // Une salve tient avant la suivante.
            assert!(PIECES.len() as f32 * ecart + 1.0 < SALVE);
        }
    }

    #[test]
    fn positions_et_feu() {
        let p = pos(106_960.0, 6_848_290.0);
        assert_eq!(p.tile, TileId { ix: 106, iy: 6848 });
        assert!((p.local[0] - 460.0).abs() < 1e-3 && (p.local[1] + 210.0).abs() < 1e-3);
        let ServerMessage::Feux { tiles, .. } = feu(5, false) else { panic!() };
        let n = tiles[0].en_feu.len();
        assert!(n > 30 && n < 200, "{n} cases");
        let ServerMessage::Feux { tiles, .. } = feu(6, true) else { panic!() };
        assert!(tiles[0].en_feu.is_empty());
        // Les messages fabriqués passent le décodeur du protocole.
        assert!(ServerMessage::decode(&feu(5, false).encode()).is_ok());
    }

    #[test]
    fn reponse_du_catalogue() {
        let mut v = MAGIQUE.to_vec();
        for b in [&b"abc"[..], &b"de"[..]] {
            v.extend_from_slice(&(b.len() as u32).to_le_bytes());
            v.extend_from_slice(b);
        }
        assert_eq!(lire_catalogue(&v), Some((&b"abc"[..], &b"de"[..])));
        assert_eq!(lire_catalogue(&v[..v.len() - 1]), None);
        v.push(0);
        assert_eq!(lire_catalogue(&v), None);
        assert_eq!(lire_catalogue(b"LBDFCATX"), None);
    }
}
