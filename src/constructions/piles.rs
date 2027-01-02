//! Dépôts au sol (SYSTEMES.md, D-05) : leurs stocks en piles de caisses, de cartons, de sacs et de
//! palettes, de part et d'autre d'une allée. Pour l'œil seul : ni obstacle, ni cible.
//!
//! Le modèle d'une ressource est une famille de l'affichage (mod `base`, E-02) :
//! `palette-<famille>` pour ce qui est sur palettes, `tas-<famille>` pour le vrac et les caisses,
//! ou un modèle de ce nom seul (conteneurs). Une ressource sans famille (arme nucléaire) n'est pas
//! dessinée.

use std::collections::{BTreeMap, HashMap};
use std::f32::consts::PI;

use bevy::prelude::*;

use beta1_common::affichage::GenreModele;
use beta1_common::asset::variante;
use beta1_common::catalogue::Catalogue;
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId, cap_radians};
use beta1_common::protocol::DepotVue;

use super::{DEPOT_PORTE, ModelesConstructions, Prets, Vue, montre_son_stock, vues};
use crate::app::{GlobeRes, VueRes};
use crate::lancement::Mode;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Dépôts dessinés à moins de cette distance du centre de la vue (m).
const RAYON: f32 = 1500.0;
/// Écart entre deux mises à jour des piles (s) : les stocks changent lentement.
const PERIODE: f32 = 0.5;
/// Constructions que les piles évitent, à moins de cette distance du dépôt (m).
const RAYON_VOISINES: f32 = 60.0;

/// Piles montrées une pour une jusqu'à ce nombre ; au-delà, de plus en plus serrées.
const EXACT: f32 = 8.0;
/// Demi-largeur de l'allée (m).
const DEMI_ALLEE: f32 = 2.3;
/// Largeur visée d'un lot le long de l'allée (m).
const LARGEUR_LOT: f32 = 6.2;
/// Passage entre deux lots, entre deux piles d'un lot (m).
const ENTRE_LOTS: f32 = 1.0;
const JEU: f32 = 0.3;
/// Profondeur au plus d'un lot, depuis l'allée, et demi-longueur de la cour où en commencer un (m).
const PROFONDEUR: f32 = 25.0;
const LONGUEUR: f32 = 48.0;
/// Un modèle plus long que cela est un conteneur : il s'empile sur deux niveaux (m).
const LONG: f32 = 5.0;
/// Pente au plus sous une pile.
const PENTE: f32 = 0.18;
/// Marge autour d'une pile pour les obstacles (m).
const MARGE: f32 = 0.2;
/// Demi-largeur d'une piste et de ses abords (m).
const DEMI_PISTE: f32 = 40.0;
/// Écart de cap d'une pile posée à la main, au plus (rad).
const TRAVERS: f32 = 0.03;

/// Préfixes des modèles, par ordre de préférence, de ce qui est sur palettes et du reste.
pub(super) const SUR_PALETTES: [&str; 3] = ["palette-", "tas-", ""];
const EN_VRAC: [&str; 3] = ["tas-", "palette-", ""];

/// Les piles d'un même modèle, et leur nombre à montrer.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lot {
    modele: String,
    piles: usize,
}

/// Une pile dans la cour : son lot, sa place (m ; x le long de l'allée, y en travers), son niveau.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pile {
    lot: usize,
    place: Vec2,
    niveau: u8,
}

/// Ce que dit le terrain d'une place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Libre,
    /// Un arbre, une pente : la suivante, peut-être.
    Prise,
    /// Un mur, une route, l'eau : la cour ne passe pas de l'autre côté.
    Barree,
}

/// Un quart de la cour : d'un côté de l'allée, du milieu vers un bout.
struct Quart {
    cote: f32,
    sens: f32,
    /// Où finit son dernier lot (m).
    bout: f32,
    /// Rien ne s'y ajoute plus.
    ferme: bool,
}

/// Cours de dépôt dessinées.
#[derive(Resource, Default)]
pub(crate) struct CoursPosees {
    cours: HashMap<u32, Cour>,
    /// Prochaine mise à jour (s depuis le lancement).
    prochaine: f32,
}

struct Cour {
    racine: Entity,
    /// Altitude de la racine (m).
    base: f32,
    cle: Cle,
}

/// Ce qui fait refaire une cour.
#[derive(Debug, Clone, PartialEq)]
struct Cle {
    pos: Pos,
    lots: Vec<Lot>,
    cap: u8,
    /// Constructions autour, par numéro.
    voisines: Vec<u32>,
}

/// Piles à montrer pour `n` piles du stock : toutes jusqu'à [`EXACT`], puis selon leur logarithme.
fn montrees(n: f32) -> usize {
    let n = (n - 1e-3).ceil().max(1.0);
    if n <= EXACT { n as usize } else { (EXACT * (1.0 + (n / EXACT).ln())).round() as usize }
}

/// Lots d'un dépôt, triés par modèle. Une pile vaut une palette du jeu, ou une pièce qui n'y
/// tient pas. `famille` : celle d'une ressource ; `existe` : ce modèle est chargé.
fn lots<'a>(
    d: &DepotVue,
    c: &Catalogue,
    famille: impl Fn(&str) -> Option<&'a str>,
    existe: impl Fn(&str) -> bool,
) -> Vec<Lot> {
    let Some(emballages) = c.emballages() else { return Vec::new() };
    let mut piles: BTreeMap<String, f32> = BTreeMap::new();
    let mut ajouter = |ressource: u16, quantite: f32, prefixes: [&str; 3]| {
        let Some(t) = c.ressources().get(usize::from(ressource)).filter(|_| quantite > 0.0) else { return };
        let Some(f) = famille(&t.id) else { return };
        let Some(modele) = prefixes.iter().map(|p| variante(p, f, "")).find(|m| existe(m)) else { return };
        let par = emballages.palette.par_colis(t);
        *piles.entry(modele).or_default() += if par > 0.0 { quantite / par } else { quantite };
    };
    for &(ressource, quantite) in &d.stocks {
        let palettes = d.emballes.iter().find(|e| e.ressource == ressource).map_or(0.0, |e| e.palettes.min(quantite));
        ajouter(ressource, palettes, SUR_PALETTES);
        ajouter(ressource, quantite - palettes, EN_VRAC);
    }
    if let Some(conteneur) = &emballages.conteneur {
        ajouter(conteneur.vide.0, crate::emballage::nombre(&d.conteneurs) as f32, EN_VRAC);
    }
    piles.into_iter().map(|(modele, n)| Lot { modele, piles: montrees(n) }).collect()
}

impl Quart {
    /// Ajoute au bout du quart `n` piles du lot `lot`, en rangées depuis l'allée, chaque colonne
    /// jusqu'au premier obstacle qui barre ; rend le nombre de celles qui n'y tiennent pas.
    fn ajouter(
        &mut self,
        (lot, n): (usize, usize),
        taille: Vec2,
        essai: &impl Fn(Vec2, Vec2) -> Place,
        piles: &mut Vec<Pile>,
    ) -> usize {
        let pas = taille + JEU;
        let colonnes = ((LARGEUR_LOT / pas.x) as usize).clamp(2, 4);
        let rangees = ((PROFONDEUR / pas.y) as usize).max(1);
        let niveaux: u8 = if taille.x > LONG { 2 } else { 1 };
        let (cote, sens, debut) = (self.cote, self.sens, self.bout + ENTRE_LOTS);
        let y = |rangee: usize| cote * (DEMI_ALLEE + (rangee as f32 + 0.5) * pas.y);
        let place = |c: usize, rangee: usize| Vec2::new(sens * (debut + (c as f32 + 0.5) * pas.x), y(rangee));
        // Ce qui barre le bord de l'allée, passage compris, arrête la cour là.
        let passage = Vec2::new(sens * (debut - ENTRE_LOTS / 2.0), y(0));
        if essai(passage, Vec2::new(ENTRE_LOTS, taille.y) / 2.0) == Place::Barree {
            self.ferme = true;
            return n;
        }
        let ouvertes = (0..colonnes).take_while(|&c| essai(place(c, 0), taille / 2.0) != Place::Barree).count();
        let mut barrees = [false; 4];
        let mut reste = n;
        for (rangee, c) in (0..rangees).flat_map(|r| (0..ouvertes).map(move |c| (r, c))) {
            if reste == 0 {
                break;
            }
            if barrees[c] {
                continue;
            }
            let place = place(c, rangee);
            match essai(place, taille / 2.0) {
                Place::Barree => barrees[c] = true,
                Place::Prise => {}
                Place::Libre => {
                    let ici = reste.min(usize::from(niveaux));
                    piles.extend((0..niveaux).take(ici).map(|niveau| Pile { lot, place, niveau }));
                    reste -= ici;
                }
            }
        }
        self.bout = debut + colonnes as f32 * pas.x;
        self.ferme = ouvertes < colonnes || self.bout > LONGUEUR;
        reste
    }
}

/// Range les lots (nombre de piles, longueur et largeur du modèle) des deux côtés de l'allée, du
/// milieu vers les bouts ; `essai` juge une place (centre, demi-dimensions). Ce qui ne tient pas
/// entre l'allée et un obstacle s'ajoute au bout de la cour. La place d'un lot ne dépend pas des
/// quantités : puiser dans l'un ne déplace pas les autres.
fn ranger(lots: &[(usize, Vec2)], essai: impl Fn(Vec2, Vec2) -> Place) -> Vec<Pile> {
    let mut quarts = [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)].map(|(cote, sens)| Quart {
        cote,
        sens,
        bout: -ENTRE_LOTS / 2.0,
        ferme: false,
    });
    let mut piles = Vec::new();
    let mut restes: Vec<(usize, usize)> = lots.iter().enumerate().map(|(lot, &(n, _))| (lot, n)).collect();
    while !restes.is_empty() {
        let mut suite = Vec::new();
        for (lot, n) in restes {
            // Son quart, ou le premier encore ouvert après lui.
            let Some(q) = (0..4).map(|k| (lot + k) % 4).find(|&q| !quarts[q].ferme) else { return piles };
            let reste = quarts[q].ajouter((lot, n), lots[lot].1, &essai, &mut piles);
            if reste > 0 {
                suite.push((lot, reste));
            }
        }
        restes = suite;
    }
    piles
}

/// Repère d'une pile couchée sur le sol, `sol` rendant sa hauteur ; `None` si la pente est trop
/// forte.
fn poser_au_sol(place: Vec2, demi: Vec2, cap: f32, sol: impl Fn(Vec2) -> f32) -> Option<Transform> {
    let (x, y) = (Vec2::from_angle(cap) * demi.x, Vec2::from_angle(cap).perp() * demi.y);
    let h = [place + x, place - x, place + y, place - y].map(&sol);
    let (px, py) = ((h[0] - h[1]) / (2.0 * demi.x), (h[2] - h[3]) / (2.0 * demi.y));
    if px.hypot(py) > PENTE {
        return None;
    }
    let axe = (2.0 * x).extend(h[0] - h[1]).normalize();
    let haut = axe.cross((2.0 * y).extend(h[2] - h[3])).normalize();
    let pied = h.iter().sum::<f32>() / 4.0;
    Some(Transform::from_translation(place.extend(pied)).with_rotation(Quat::from_mat3(&Mat3::from_cols(
        axe,
        haut.cross(axe),
        haut,
    ))))
}

/// Cap d'une pile (rad) : sa face marquée vers l'allée, un peu de travers.
fn cap_pile(p: &Pile) -> f32 {
    let graine = p.place.x * 12.989 + p.place.y * 78.233;
    let travers = ((graine.sin() * 43_758.547).fract()) * TRAVERS;
    if p.place.y > 0.0 { travers } else { PI + travers }
}

/// Une construction qui montre elle-même le stock du dépôt (plateforme de largage).
fn porte(prets: &Prets, state: &crate::state::ClientState, c: &Catalogue, voisines: &[Vue], d: &DepotVue) -> bool {
    voisines.iter().filter(|v| v.batie() && v.pos.distance(d.pos) <= DEPOT_PORTE).any(|v| {
        c.constructions()
            .get(usize::from(v.genre))
            .is_some_and(|t| montre_son_stock(prets, state.affichage.as_ref(), t))
    })
}

/// Les tiles de la cour sont chargées : son relief et ses obstacles sont connus.
fn chargee(terrain: &Terrain, centre: Pos) -> bool {
    let r = RAYON_VOISINES;
    [[-r, -r], [-r, r], [r, -r], [r, r]].iter().all(|&d| terrain.altitude(centre.offset(d)).is_some())
}

/// Range et pose une cour sous une nouvelle racine.
fn poser_cour(
    commands: &mut Commands,
    prets: &Prets,
    terrain: &Terrain,
    catalogue: &Catalogue,
    voisines: &[Vue],
    cle: &Cle,
    racine_t: Transform,
) -> Entity {
    let base = racine_t.translation.z;
    let tour = cap_radians(cle.cap);
    let monde = |p: Vec2| cle.pos.offset(Vec2::from_angle(tour).rotate(p).to_array());
    let sol = |p: Vec2| terrain.altitude(monde(p)).map_or(0.0, |z| z - base);
    let emprises: Vec<Emprise> = voisines
        .iter()
        .filter(|v| v.niveau == 0)
        .filter_map(|v| catalogue.constructions().get(usize::from(v.genre)).map(|t| Emprise::de(t, v.pos, v.cap)))
        .collect();
    let troncs = terrain.troncs(cle.pos, RAYON_VOISINES);
    let pistes = terrain.pistes_autour(cle.pos).unwrap_or_default();
    let essai = |place: Vec2, demi: Vec2| {
        let e = Emprise::new(monde(place), cle.cap, 2.0 * (demi.x + MARGE), 2.0 * (demi.y + MARGE));
        let passe = |&(t, k): &(TileId, usize)| terrain.constructible(t, k) == Some(true) && !terrain.voie(t, k);
        if emprises.iter().any(|o| o.recouvre(&e)) || !e.cases().iter().all(passe) {
            Place::Barree
        } else if troncs.iter().any(|&a| e.contient(a, MARGE))
            || pistes.iter().any(|(r, p)| p.distance(r.tile, e.centre) < DEMI_PISTE)
            || poser_au_sol(place, demi, 0.0, sol).is_none()
        {
            Place::Prise
        } else {
            Place::Libre
        }
    };
    let mut modeles: Vec<_> = cle.lots.iter().filter_map(|l| Some((l.piles, prets.modeles.get(&l.modele)?))).collect();
    // Les conteneurs, encombrants, aux bouts de la cour.
    modeles.sort_by_key(|(_, m)| m.taille.x > LONG);
    let tailles: Vec<(usize, Vec2)> = modeles.iter().map(|(n, m)| (*n, m.taille.truncate())).collect();
    let racine = commands.spawn((racine_t, Visibility::Visible)).id();
    for p in ranger(&tailles, essai) {
        let modele = modeles[p.lot].1;
        let Some(mut place) = poser_au_sol(p.place, modele.taille.truncate() / 2.0, cap_pile(&p), sol) else {
            continue;
        };
        place.translation += place.rotation * Vec3::Z * (f32::from(p.niveau) * modele.taille.z);
        modele.poser(commands, racine, place, None);
    }
    racine
}

/// Dessine les dépôts au sol proches de la vue par leurs stocks ; retire les autres.
#[allow(clippy::too_many_arguments)]
pub(crate) fn afficher_depots(
    mut commands: Commands,
    temps: Res<Time>,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    mode: Res<Mode>,
    terrain: Res<Terrain>,
    fenetres: Query<&Window>,
    m: Res<ModelesConstructions>,
    mut posees: ResMut<CoursPosees>,
    mut transforms: Query<&mut Transform>,
) {
    let posees = &mut *posees;
    let h = fenetres.single().map_or(720.0, |f| f.height());
    let visible = |v: &crate::vue::Vue| *mode != Mode::Editeur && !globe.actif() && v.distance(h) <= RAYON;
    let (Some(prets), Some(v), Some(catalogue)) = (&m.prets, vue.0.as_ref().filter(|v| visible(v)), &state.0.catalogue)
    else {
        for (_, c) in posees.cours.drain() {
            commands.entity(c.racine).despawn();
        }
        return;
    };
    // Le rendu est relatif à un point qui change : les racines suivent à chaque image.
    let racine_t = |pos: Pos, cap: u8, base: f32| super::transform(v, pos, cap, (base, 0.0));
    for c in posees.cours.values() {
        let t = racine_t(c.cle.pos, c.cle.cap, c.base);
        if let Ok(mut tr) = transforms.get_mut(c.racine)
            && *tr != t
        {
            *tr = t;
        }
    }
    if temps.elapsed_secs() < posees.prochaine {
        return;
    }
    posees.prochaine = temps.elapsed_secs() + PERIODE;
    let proches: Vec<&DepotVue> =
        state.0.depots.iter().filter(|d| !d.mairie && d.pos.distance(v.centre) < RAYON).collect();
    posees.cours.retain(|numero, c| {
        let garde = proches.iter().any(|d| d.numero == *numero);
        if !garde {
            commands.entity(c.racine).despawn();
        }
        garde
    });
    let affichage = state.0.affichage.as_ref();
    for d in proches {
        // Relief pas encore là : à la prochaine mise à jour.
        let Some(base) = terrain.altitude(d.pos).filter(|_| chargee(&terrain, d.pos)) else { continue };
        let voisines = vues(&state.0, d.pos, RAYON_VOISINES);
        // Dans un bâtiment ou sur une construction qui montre son stock : rien dehors (B-02).
        let dehors = !porte(prets, &state.0, catalogue, &voisines, d) && terrain.batiment_sous(d.pos).is_none();
        let famille = |id: &str| affichage.and_then(|a| a.modele(GenreModele::Ressource, id)).filter(|_| dehors);
        let cap = voisines
            .iter()
            .filter(|c| c.batie())
            .min_by(|a, b| a.pos.distance(d.pos).total_cmp(&b.pos.distance(d.pos)).then(a.numero.cmp(&b.numero)));
        let cle = Cle {
            pos: d.pos,
            lots: lots(d, catalogue, famille, |m| prets.modeles.contains_key(m)),
            cap: cap.map_or(0, |c| c.cap),
            voisines: voisines.iter().map(|c| c.numero).collect(),
        };
        if posees.cours.get(&d.numero).is_some_and(|c| c.cle == cle) {
            continue;
        }
        let t = racine_t(d.pos, cle.cap, base);
        let racine = poser_cour(&mut commands, prets, &terrain, catalogue, &voisines, &cle, t);
        if let Some(ancienne) = posees.cours.insert(d.numero, Cour { racine, base, cle }) {
            commands.entity(ancienne.racine).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::catalogue::{
        Contenu, Emballages, IdRessource, TypeConteneur, TypeEmballage, TypeRessource, UniteCompte,
    };
    use beta1_common::protocol::{ConteneurVue, EmballeVue};

    const PALETTE: Vec2 = Vec2::new(1.2, 0.8);

    fn catalogue() -> Catalogue {
        let r = |id: &str, unite, masse, volume| TypeRessource { id: id.into(), unite, masse, volume, feu: 0.0 };
        let colis = |masse, volume| TypeEmballage { masse, volume, contenant: None, rapidite: 2.0, debit: 1.0 };
        Catalogue::new(Contenu {
            mods: vec![("base".into(), "0".into())],
            ressources: vec![
                r("conteneur-vide", UniteCompte::Piece, 2200.0, 38_000.0),
                r("gazole", UniteCompte::Litre, 0.84, 1.0),
                r("obus", UniteCompte::Piece, 45.0, 30.0),
                r("ration", UniteCompte::Piece, 2.0, 3.0),
            ],
            emballages: Some(Emballages {
                caisse: colis(40.0, 60.0),
                palette: colis(1000.0, 1500.0),
                conteneur: Some(TypeConteneur { masse: 13_500.0, volume: 33_000.0, vide: IdRessource(0), debit: 2.0 }),
            }),
            ..Default::default()
        })
        .unwrap()
    }

    fn depot() -> DepotVue {
        DepotVue {
            numero: 1,
            pos: Pos { tile: TileId { ix: 396, iy: 6931 }, local: [0.0; 2] },
            rayon: 50.0,
            stocks: vec![(1, 5000.0), (2, 23.0), (3, 1200.0)],
            emballes: vec![EmballeVue { ressource: 3, caisses: 0.0, palettes: 1000.0 }],
            conteneurs: vec![ConteneurVue { nombre: 1, contenu: vec![(3, 500.0)] }],
            mairie: false,
            ferme: false,
            ruine: None,
            navire: None,
            fosse: None,
        }
    }

    fn famille(id: &str) -> Option<&'static str> {
        match id {
            "conteneur-vide" => Some("conteneur-20"),
            "obus" => Some("obus"),
            "ration" => Some("vivres"),
            _ => None,
        }
    }

    /// Toutes les piles jusqu'à huit, puis toujours plus, mais de moins en moins vite.
    #[test]
    fn piles_montrees() {
        assert_eq!([0.2, 1.0, 1.0004, 1.2, 8.0].map(montrees), [1, 1, 1, 2, 8]);
        let suite: Vec<usize> = (8..5000).map(|n| montrees(n as f32)).collect();
        assert!(suite.windows(2).all(|w| w[0] <= w[1]));
        assert!(montrees(300.0) > montrees(100.0) && montrees(5000.0) < 65);
    }

    /// Les palettes prennent leur modèle, le reste le sien ; à défaut, l'autre ; ni liquide, ni
    /// modèle absent.
    #[test]
    fn lots_d_un_depot() {
        let charges = ["conteneur-20", "palette-obus", "palette-vivres", "tas-vivres"];
        let l = lots(&depot(), &catalogue(), famille, |m| charges.contains(&m));
        let l: Vec<(&str, usize)> = l.iter().map(|l| (l.modele.as_str(), l.piles)).collect();
        // Vingt-deux obus par palette, cinq cents rations : deux palettes, et deux cents en vrac.
        assert_eq!(l, [("conteneur-20", 1), ("palette-obus", 2), ("palette-vivres", 2), ("tas-vivres", 1)]);
        assert!(lots(&depot(), &catalogue(), famille, |_| false).is_empty());
        assert!(lots(&depot(), &catalogue(), |_| None, |_| true).is_empty());
    }

    /// Un terrain nu, sauf un arbre et ce rectangle (centre, demi-dimensions) qui barre.
    fn terrain(mur: Vec2, demi_mur: Vec2) -> impl Fn(Vec2, Vec2) -> Place {
        let touche = |p: Vec2, d: Vec2, q: Vec2, e: Vec2| (p - q).abs().cmplt(d + e).all();
        move |p, d| {
            if touche(p, d, mur, demi_mur) {
                Place::Barree
            } else if touche(p, d, Vec2::new(4.0, 5.0), Vec2::splat(0.2)) {
                Place::Prise
            } else {
                Place::Libre
            }
        }
    }

    const LOIN: Vec2 = Vec2::splat(1000.0);

    /// Les piles sont toutes posées, ne se touchent pas, et laissent libres l'allée et l'arbre.
    #[test]
    fn cour_rangee() {
        let conteneur = Vec2::new(6.06, 2.44);
        let l = [(30, PALETTE), (12, Vec2::new(2.4, 0.8)), (5, PALETTE), (7, conteneur), (20, PALETTE), (3, PALETTE)];
        let essai = terrain(LOIN, Vec2::ONE);
        let piles = ranger(&l, &essai);
        for (k, (n, _)) in l.iter().enumerate() {
            assert_eq!(piles.iter().filter(|p| p.lot == k).count(), *n, "lot {k}");
        }
        for (i, a) in piles.iter().enumerate() {
            let da = l[a.lot].1 / 2.0;
            assert!(a.place.y.abs() - da.y >= DEMI_ALLEE, "dans l'allée : {a:?}");
            assert_eq!(essai(a.place, da), Place::Libre, "{a:?}");
            for b in piles.iter().skip(i + 1).filter(|b| b.niveau == a.niveau) {
                let (e, s) = ((a.place - b.place).abs(), da + l[b.lot].1 / 2.0);
                assert!(e.x > s.x || e.y > s.y, "{a:?} touche {b:?}");
            }
        }
        // Un conteneur du dessus en a un dessous.
        for p in piles.iter().filter(|p| p.niveau == 1) {
            assert!(piles.iter().any(|q| q.niveau == 0 && q.place == p.place && q.lot == p.lot));
        }
    }

    /// Un mur arrête les rangées ; ce qui ne tient pas devant lui s'ajoute au bout de la cour, et
    /// rien ne passe derrière, ni un mur en travers de l'allée.
    #[test]
    fn cour_bornee_par_un_mur() {
        let l = [(30, PALETTE), (4, PALETTE)];
        let piles = ranger(&l, terrain(Vec2::new(0.0, 8.0), Vec2::new(100.0, 0.4)));
        assert_eq!(piles.len(), 34);
        assert!(piles.iter().all(|p| p.place.y < 8.0));
        let dessous = piles.iter().filter(|p| p.lot == 1).map(|p| p.place).collect::<Vec<_>>();
        let seul = ranger(&l, terrain(LOIN, Vec2::ONE));
        assert!(seul.iter().filter(|p| p.lot == 1).all(|p| dessous.contains(&p.place)), "l'autre lot a bougé");
        // Quarante-quatre tiennent avant le mur, le reste va de l'autre côté de l'allée.
        let piles = ranger(&[(60, PALETTE), (4, PALETTE)], terrain(Vec2::new(4.0, 0.0), Vec2::new(0.4, 100.0)));
        assert_eq!(piles.len(), 64);
        assert!(piles.iter().all(|p| p.place.x < 3.6));
        // Rien de libre : rien de posé, et l'on s'arrête.
        assert!(ranger(&l, |_, _| Place::Barree).is_empty());
        assert!(ranger(&l, |_, _| Place::Prise).is_empty());
    }

    /// Puiser dans un lot n'y retire que ses dernières piles, sans déplacer les autres.
    #[test]
    fn puiser_ne_deplace_rien() {
        let nu = |_: Vec2, _: Vec2| Place::Libre;
        let plein = ranger(&[(30, PALETTE), (9, PALETTE), (4, PALETTE), (4, PALETTE), (6, PALETTE)], nu);
        let puise = ranger(&[(11, PALETTE), (9, PALETTE), (4, PALETTE), (4, PALETTE), (6, PALETTE)], nu);
        assert_eq!(puise.len() + 19, plein.len());
        assert!(puise.iter().all(|p| plein.contains(p)));
    }

    /// Une pile épouse une pente douce, refuse une pente forte, et tourne sa face vers l'allée.
    #[test]
    fn pile_sur_la_pente() {
        let pente = |p: Vec2| 0.1 * p.x - 0.05 * p.y;
        for y in [5.0, -5.0] {
            let p = Pile { lot: 0, place: Vec2::new(3.0, y), niveau: 0 };
            let t = poser_au_sol(p.place, PALETTE / 2.0, cap_pile(&p), pente).unwrap();
            for coin in [Vec3::ZERO, Vec3::new(0.6, 0.4, 0.0), Vec3::new(-0.6, 0.4, 0.0)] {
                let q = t.transform_point(coin);
                assert!((q.z - pente(q.truncate())).abs() < 1e-3, "{q}");
            }
            assert!((t.rotation * Vec3::Z).z > 0.9, "à l'envers");
            assert!((t.rotation * Vec3::NEG_Y).y * y < 0.0, "dos à l'allée");
        }
        assert!(poser_au_sol(Vec2::ZERO, PALETTE / 2.0, 0.0, |p| 0.3 * p.x).is_none());
    }
}
