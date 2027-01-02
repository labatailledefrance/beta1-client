//! Aperçu du placement : où le serveur posera les membres d'un groupe et d'une formation, ce que devient une
//! formation décomposée, et quel objet est sous le curseur (logique pure).
//!
//! Le serveur (`beta1-server`, `unites::places_espacees`) pose chaque membre sur une case
//! de 2 m praticable à pied, hors de l'eau, en anneaux carrés autour du point tournés avec
//! le cap du groupe (`beta1_common::formation`), à l'écart du véhicule (3 m pour un soldat)
//! des membres déjà posés. L'éditeur suit le même ordre sans connaître le terrain
//! praticable : l'aperçu est exact sur un sol dégagé ; près de l'eau ou d'un bâtiment, le
//! serveur décale les membres vers les cases libres. Les groupes d'une formation prennent
//! leur place de son dispositif, du même calcul que le serveur (`formation::deploiement`).

use std::sync::OnceLock;

use beta1_common::catalogue::{Catalogue, cap_scenario};
use beta1_common::emprise::CASE;
use beta1_common::formation::{deploiement, espacees, groupes};
use beta1_common::geo::Pos;

use super::document::{Detail, Document, Id, Lieu, Objet, lieu_de, pos_de};
use super::flotte::appontages;
use super::places::{Place, vues_de};
use super::types::Types;

/// Cases d'une tile, par côté.
const GRID: i32 = beta1_common::tile::sections::GRID as i32;
/// Anneaux parcourus au plus autour du point.
const RAYON_DEPLOIEMENT: i32 = 50;
/// Écart d'un soldat en formation (m), sans motorisation.
pub const ECART_FORMATION: f32 = 3.0;

/// Ordre des cases autour du point pour le cap `cap` (`beta1_common::formation::cases`) :
/// 10 201 cases tournées et dédoublonnées dans un ensemble haché, calculées une fois par cap
/// puis gardées (80 ko chacune) ; l'aperçu des groupes est refait à chaque image.
fn ordre(cap: u8) -> &'static [(i32, i32)] {
    /// Décalages (i, j) d'une formation, dans l'ordre de pose.
    type Ordre = Box<[(i32, i32)]>;
    static ORDRES: [OnceLock<Ordre>; 256] = [const { OnceLock::new() }; 256];
    ORDRES[usize::from(cap)].get_or_init(|| beta1_common::formation::cases(cap, RAYON_DEPLOIEMENT).into_boxed_slice())
}

/// Places de membres aux écarts `ecarts` (m) autour de `centre`, dans l'ordre, la formation tournée du cap `cap`
/// (1/256 de tour depuis l'est), comme le serveur sur un sol entièrement praticable
/// (`beta1_common::formation::espacees`) ; dans la tile du centre.
pub fn places(centre: Pos, ecarts: &[f32], cap: u8) -> Vec<Pos> {
    let (i0, j0) = (((centre.local[0] + 500.0) / CASE) as i32, ((centre.local[1] + 500.0) / CASE) as i32);
    let dedans = |di: i32, dj: i32| (0..GRID).contains(&(i0 + di)) && (0..GRID).contains(&(j0 + dj));
    let milieu = |k: i32| (k as f32 + 0.5) * CASE - 500.0;
    let cases = espacees(ordre(cap), ecarts, dedans).into_iter();
    let mut places: Vec<Pos> =
        cases.map(|(di, dj)| Pos { tile: centre.tile, local: [milieu(i0 + di), milieu(j0 + dj)] }).collect();
    for ecart in &ecarts[places.len()..] {
        places.push(centre.offset([0.0, -(places.len() as f32) * CASE.max(*ecart)]));
    }
    places
}

/// Un membre posé : son type (identifiant d'un objet `unite`), sa place et son cap (1/256 de tour depuis l'est).
pub(super) type Membre<'a> = (&'a str, Pos, u8);

/// Membres d'un groupe et leurs places autour de `centre`, comme le serveur sur un sol dégagé, tournés du cap `cap`
/// (1/256 de tour depuis l'est).
pub(super) fn membres<'a>(
    types: &Types,
    centre: Pos,
    membres: impl Iterator<Item = &'a str> + Clone,
    cap: u8,
) -> Vec<Membre<'a>> {
    let ecarts: Vec<f32> = membres.clone().map(|m| types.unites.get(m).map_or(ECART_FORMATION, |t| t.ecart)).collect();
    let places = places(centre, &ecarts, cap);
    membres.zip(places).map(|(m, p)| (m, p, cap)).collect()
}

/// Où est un groupe d'une formation posée en `centre`, et son cap, d'après la place que lui donne le scénario.
fn a_sa_place(centre: Pos, p: &Place) -> Option<(Pos, u8)> {
    let l = lieu_de(centre);
    Some((pos_de(Lieu { x: l.x + p.ecart[0], y: l.y + p.ecart[1], ..l })?, cap_scenario(p.cap)))
}

/// Membres que pose un objet du document, et leurs places : ceux d'un groupe, ou de tous les groupes d'une
/// formation ; aucun pour les autres genres, et pour une formation que le catalogue ne connaît pas.
pub(super) fn troupes<'a>(
    c: Option<&'a Catalogue>,
    types: &Types,
    detail: &'a Detail,
    centre: Pos,
    cap: u8,
) -> Vec<Membre<'a>> {
    match detail {
        Detail::Groupe { membres: m, .. } => membres(types, centre, m.iter().map(String::as_str), cap),
        Detail::Formation { modele, places, .. } => {
            let Some((c, t)) = c.zip(types.formations.get(modele)) else { return Vec::new() };
            let mut v = Vec::new();
            for (k, (p, unites)) in groupes(c, t.indice, centre, cap).into_iter().enumerate() {
                let (p, cap) = places.get(k).and_then(|x| a_sa_place(centre, x)).unwrap_or((p, cap));
                v.extend(membres(types, p, unites.iter().filter_map(|u| c.unite(*u)).map(|u| u.id.as_str()), cap));
            }
            v
        }
        _ => Vec::new(),
    }
}

/// Points où l'on attrape un objet : le sien, et ceux des membres d'un groupe ou d'une formation ; rien de ce qui est
/// à bord d'un navire (on attrape le navire), sauf un aéronef, à son spot sur le pont.
pub(super) fn prises(doc: &Document, c: Option<&Catalogue>, types: &Types) -> Vec<(Id, Pos)> {
    let au_pont = appontages(doc, types).into_iter();
    let mut v: Vec<(Id, Pos)> = au_pont.filter_map(|(id, spot)| Some((id, spot?.pos))).collect();
    for o in doc.objets() {
        if doc.porteur(o).is_some() {
            continue;
        }
        let Some(p) = pos_de(o.lieu) else { continue };
        v.push((o.id, p));
        v.extend(troupes(c, types, &o.detail, p, cap_scenario(o.cap)).into_iter().map(|(_, q, _)| (o.id, q)));
    }
    v
}

/// Ce qui remplace une formation qu'on décompose : ses membres directs en un groupe, et chacune de ses subordonnées,
/// à la place où la formation les posait ; `None` si elle n'a pas de subordonnées.
pub(super) fn morceaux(c: &Catalogue, types: &Types, o: &Objet) -> Option<Vec<(Lieu, f64, Detail)>> {
    let Detail::Formation { modele, regiment, rayon_degage, a_bord, places } = &o.detail else { return None };
    let t = types.formations.get(modele).filter(|t| t.decomposable)?;
    let cap = cap_scenario(o.cap);
    let d = deploiement(c, t.indice, pos_de(o.lieu)?, cap)?;
    let (regiment, rayon_degage, a_bord) = (regiment.clone(), *rayon_degage, a_bord.clone());
    // Les places que le scénario donne, dans l'ordre : le commandement prend la première, chacune les siennes.
    let mut reste = places.as_slice();
    let mut prendre = |n: usize| {
        let (siennes, suite) = reste.split_at(n.min(reste.len()));
        reste = suite;
        siennes
    };
    let ailleurs = |ecart: [f64; 2]| Lieu { x: o.lieu.x + ecart[0], y: o.lieu.y + ecart[1], ..o.lieu };
    let mut v = Vec::with_capacity(d.subordonnees.len() + 1);
    if !d.membres.is_empty() {
        let membres = d.membres.iter().filter_map(|u| c.unite(*u)).map(|u| u.id.clone()).collect();
        let groupe = Detail::Groupe { membres, regiment: regiment.clone(), rayon_degage, a_bord: a_bord.clone() };
        let place = prendre(1).first().map(|p| (ailleurs(p.ecart), p.cap));
        let (lieu, cap) = place.unwrap_or((lieu_de(d.commandement), o.cap));
        v.push((lieu, cap, groupe));
    }
    for (m, p) in d.subordonnees {
        let (modele, regiment, a_bord) = (c.formation(m)?.id.clone(), regiment.clone(), a_bord.clone());
        let siens = groupes(c, m, p, cap).len();
        let siennes = prendre(siens);
        // Placée entière, elle est là où est son premier groupe ; sinon, à sa place du dispositif.
        let premier = siennes.first().filter(|_| siennes.len() == siens).map(|p| ailleurs(p.ecart));
        let lieu = premier.unwrap_or_else(|| lieu_de(p));
        let places = vues_de(siennes, [lieu.x - o.lieu.x, lieu.y - o.lieu.y]);
        v.push((lieu, o.cap, Detail::Formation { modele, regiment, rayon_degage, a_bord, places }));
    }
    Some(v)
}

/// Le plus proche de `p` des points donnés, à moins de `rayon` m.
pub fn plus_proche<T: Copy>(points: impl IntoIterator<Item = (T, Pos)>, p: Pos, rayon: f32) -> Option<T> {
    points
        .into_iter()
        .map(|(t, q)| (t, q.distance(p)))
        .filter(|(_, d)| *d <= rayon)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(t, _)| t)
}

#[cfg(test)]
pub(in crate::editeur) mod tests {
    use super::*;
    use beta1_common::catalogue::{Contenu, ElementFormation, IdFormation, IdUnite, TypeFormation};
    use beta1_common::emprise::CASE;
    use beta1_common::formation::NORD;
    use beta1_common::geo::TileId;
    use beta1_common::protocol::Echelon;

    /// Catalogue d'essai : un groupe de combat (un chef, deux fusiliers), une section (un chef, trois groupes).
    pub fn catalogue() -> Catalogue {
        let f = |id: &str, echelon, membres, elements| TypeFormation {
            id: id.into(),
            echelon,
            membres,
            elements,
            ecart: 40.0,
            numerotee: true,
            instruction: None,
        };
        let (chef, fusilier) = (IdUnite(0), IdUnite(1));
        let groupes = vec![ElementFormation { modele: IdFormation(0), nombre: 3 }];
        let formations = vec![
            f("groupe-de-combat", Echelon::Groupe, vec![chef, fusilier, fusilier], vec![]),
            f("section", Echelon::Section, vec![chef], groupes),
        ];
        Catalogue::new(Contenu { formations, ..crate::commandement::tests::contenu() }).unwrap()
    }

    const SECTION: &str = r#"[scenario]
graine = 1

# La section de garnison.
[[scenario.formations]]
formation = "section"
zone = "LAMB93"
x = 102500.0
y = 6848500.0
cap = 90.0
regiment = "ri-126"

[[scenario.formations]]
formation = "groupe-de-combat"
zone = "LAMB93"
x = 103500.0
y = 6848500.0
"#;

    #[test]
    fn les_troupes_d_une_formation() {
        let c = catalogue();
        let types = Types::du_catalogue(&c, |_, _| None);
        let doc = Document::lire(SECTION).unwrap();
        let o = &doc.objets()[0];
        let p = pos_de(o.lieu).unwrap();
        let cap = cap_scenario(o.cap);
        let v = troupes(Some(&c), &types, &o.detail, p, cap);
        assert_eq!(v.len(), 10);
        assert_eq!(v.iter().filter(|(u, _, _)| *u == "fusilier").count(), 6);
        // Face à l'est : le chef derrière le premier rang, donc à l'ouest du point.
        assert_eq!(v[0].0, "chef-de-groupe");
        assert!(p.vector_to(v[0].1)[0] < -15.0, "{:?}", p.vector_to(v[0].1));
        // Chacun est une prise de l'objet, et son point aussi ; sans catalogue, le point seul.
        let id = o.id;
        assert_eq!(prises(&doc, Some(&c), &types).iter().filter(|(i, _)| *i == id).count(), 11);
        assert_eq!(prises(&doc, None, &types).len(), 2);
    }

    #[test]
    fn une_formation_decomposee_garde_ses_places() {
        let c = catalogue();
        let types = Types::du_catalogue(&c, |_, _| None);
        let mut doc = Document::lire(SECTION).unwrap();
        let places = |doc: &Document| {
            let mut v: Vec<(String, [i32; 2])> = Vec::new();
            for o in doc.objets() {
                let p = pos_de(o.lieu).unwrap();
                let troupes = troupes(Some(&c), &types, &o.detail, p, cap_scenario(o.cap));
                v.extend(troupes.into_iter().map(|(u, q, _)| (u.to_owned(), q.local.map(|x| x.round() as i32))));
            }
            v.sort();
            v
        };
        let avant = places(&doc);
        let (section, groupe) = (doc.objets()[0].clone(), doc.objets()[1].clone());
        assert!(morceaux(&c, &types, &groupe).is_none(), "sans subordonnées");
        let m = morceaux(&c, &types, &section).unwrap();
        let ids = doc.decomposer(section.id, &m).unwrap();
        assert_eq!(ids.len(), 4);
        assert_eq!(places(&doc), avant);
        // Un groupe pour le chef, trois formations à la place de la section, son commentaire devant la première.
        assert_eq!(doc.objets().len(), 5);
        assert_eq!(doc.objets()[4].lieu.x, 103_500.0);
        let t = doc.texte();
        assert!(t.contains("# La section de garnison.\n[[scenario.formations]]\nzone = \"LAMB93\""), "{t}");
        assert_eq!(t.matches("regiment = \"ri-126\"").count(), 4, "{t}");
        assert_eq!(t.matches("cap = 90.0").count(), 4, "{t}");
        assert_eq!(Document::lire(&t).unwrap().objets(), doc.objets());
    }

    /// Une formation dont le scénario place les groupes un par un : chacun où il le dit, à son cap, avant comme
    /// après l'avoir décomposée.
    #[test]
    fn une_formation_placee_groupe_par_groupe() {
        let places = "places = [\n  { x = 5.0, y = 5.0, cap = 90.0, ordre = { batir = { x = 1.0, y = 2.0 } } },\n  \
                      { x = 101.0, y = 1.0 },\n  { x = 201.0, y = 1.0, cap = 180.0 },\n  { x = 301.0, y = 1.0 },\n]\n";
        let texte = SECTION.replacen("regiment = \"ri-126\"\n", &format!("regiment = \"ri-126\"\n{places}"), 1);
        let c = catalogue();
        let types = Types::du_catalogue(&c, |_, _| None);
        let mut doc = Document::lire(&texte).unwrap();
        let section = doc.objets()[0].clone();
        // Les chefs des groupes : le premier homme de chacun est sur la case de sa place.
        let chefs = |doc: &Document| {
            let mut v: Vec<([i32; 2], u8)> = Vec::new();
            for o in doc.objets().iter().filter(|o| o.lieu.x < 103_400.0) {
                let troupes = troupes(Some(&c), &types, &o.detail, pos_de(o.lieu).unwrap(), cap_scenario(o.cap));
                let chefs = troupes.into_iter().filter(|(u, _, _)| *u == "chef-de-groupe");
                v.extend(chefs.map(|(_, q, cap)| (q.local.map(|x| x.floor() as i32), cap)));
            }
            v.sort_unstable();
            v
        };
        let attendus = [([5, 5], 0), ([101, 1], NORD), ([201, 1], 192), ([301, 1], NORD)];
        assert_eq!(chefs(&doc), attendus);
        let m = morceaux(&c, &types, &section).unwrap();
        doc.decomposer(section.id, &m).unwrap();
        assert_eq!(chefs(&doc), attendus);
        // L'ordre du commandement le suit.
        assert_eq!(doc.texte().matches("ordre = { batir").count(), 1, "{}", doc.texte());
    }

    fn centre() -> Pos {
        Pos { tile: TileId { ix: 102, iy: 6848 }, local: [-49.3, 10.2] }
    }

    #[test]
    fn soldats_en_anneaux_autour_de_la_case_du_centre() {
        let p = places(centre(), &[ECART_FORMATION; 3], NORD);
        // Case du centre : (225, 255), centre de case (-49, 11).
        assert_eq!(p[0].local, [-49.0, 11.0]);
        // Puis l'anneau 1 dans l'ordre du serveur, à 3 m au moins : (-1, -1) est à 2,8 m, refusé.
        assert!(p.windows(2).all(|w| w[0].distance(w[1]) >= ECART_FORMATION));
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn vehicules_a_leur_ecart() {
        let p = places(centre(), &[12.0; 9], NORD);
        for (k, a) in p.iter().enumerate() {
            for b in &p[k + 1..] {
                assert!(a.distance(*b) >= 12.0);
            }
        }
        // Tous à moins de 50 cases du centre.
        assert!(p.iter().all(|q| q.distance(centre()) < 50.0 * CASE * 1.5));
    }

    #[test]
    fn hors_de_la_tile_en_ligne_derriere() {
        // Au bord de la tile : les cases de la tile voisine ne comptent pas (comme au serveur).
        let bord = Pos { tile: TileId { ix: 0, iy: 0 }, local: [499.0, 499.0] };
        let p = places(bord, &[0.0; 2], NORD);
        assert_eq!(p[0].local, [499.0, 499.0]);
        assert_eq!(p.len(), 2);
    }

    #[test]
    fn formation_tournee_avec_le_cap() {
        // Vers l'ouest (un quart de tour depuis le nord) : chaque place tournée autour de la case du centre.
        let six = [ECART_FORMATION; 6];
        let (nord, ouest) = (places(centre(), &six, NORD), places(centre(), &six, 128));
        let c = nord[0];
        assert_eq!(ouest[0], c);
        for (a, b) in nord.iter().zip(&ouest) {
            let [x, y] = c.vector_to(*a);
            let [u, v] = c.vector_to(*b);
            assert!((u + y).abs() < 1e-3 && (v - x).abs() < 1e-3, "{a:?} {b:?}");
        }
    }

    #[test]
    fn le_plus_proche_dans_le_rayon() {
        let c = centre();
        let pts = [(1, c.offset([10.0, 0.0])), (2, c.offset([3.0, 0.0])), (3, c.offset([-2.0, 0.0]))];
        assert_eq!(plus_proche(pts, c, 5.0), Some(3));
        assert_eq!(plus_proche(pts, c, 1.0), None);
    }
}
