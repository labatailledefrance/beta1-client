//! Plans de l'affichage Construction (CONSTRUCTIONS.md, Plans) : leur carte, avec le plan vu de
//! dessus, et leur fiche (éléments par type, coût total et stock à portée, travail, bâtisseurs,
//! éléments impossibles sous la souris). La pose est dans [`crate::constructions::pose`].

use std::collections::{BTreeMap, BTreeSet};

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use beta1_common::catalogue::{Catalogue, Categorie, IdRessource, IdUnite, Plan, TypeConstruction};
use beta1_common::emprise::Emprise;
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::DepotVue;

use super::construction::{Ligne, REMBLAI_DIT, a_portee, duree, ligne_grue};
use crate::charte::*;
use crate::constructions::Placement;
use crate::constructions::plan::PlanPose;
use crate::nombres::nombre;
use crate::textes::{Textes, minuscule};

/// Bâtisseurs pour lesquels la fiche donne la durée d'un plan : une section du génie au travail.
const EQUIPE: f32 = 10.0;
/// Opacité d'un élément qui passe par-dessus les autres (filet), dans la vue de dessus.
const VOILE: f32 = 0.45;

/// Marge autour du plan, dans la vue de dessus.
const MARGE_VUE: f32 = 1.04;

/// Centre du plan pour le dessiner : n'importe quel point convient.
const PIVOT: Pos = Pos { tile: TileId { ix: 0, iy: 0 }, local: [0.0; 2] };

/// Types du plan et combien de fois, dans l'ordre du catalogue.
fn par_type<'a>(c: &'a Catalogue, plan: &Plan) -> Vec<(u16, &'a TypeConstruction, usize)> {
    let mut n: BTreeMap<u16, usize> = BTreeMap::new();
    for e in &plan.elements {
        *n.entry(e.genre.0).or_default() += 1;
    }
    n.into_iter().filter_map(|(g, n)| Some((g, c.constructions().get(usize::from(g))?, n))).collect()
}

/// Couleur d'un élément vu de dessus, selon sa catégorie.
fn couleur(t: &TypeConstruction) -> Color {
    match t.categorie {
        Categorie::Defenses => PAPIER,
        Categorie::Franchissement => CUIVRE,
        Categorie::Soutien => AMI,
    }
}

/// Mètres par pixel d'une vue de `l` × `h` pixels qui montre toutes ces emprises, centrée sur le
/// pivot, avec un peu de marge.
fn metres_par_pixel<'a>(emprises: impl Iterator<Item = &'a Emprise>, (l, h): (u32, u32)) -> f32 {
    let demi = emprises.fold([1.0f32; 2], |m, e| {
        let (c, [ax, ay], [long, large]) = (PIVOT.vector_to(e.centre), e.axe.map(f32::abs), e.demi);
        [m[0].max(c[0].abs() + ax * long + ay * large), m[1].max(c[1].abs() + ay * long + ax * large)]
    });
    MARGE_VUE * (2.0 * demi[0] / l as f32).max(2.0 * demi[1] / h as f32)
}

/// Le plan vu de dessus, le nord en haut, en `l` × `h` pixels : l'emprise de ses éléments, chacun
/// de la couleur de sa catégorie ; ce qui passe par-dessus les autres, en voile.
pub(super) fn vue_de_dessus(c: &Catalogue, plan: &Plan, (l, h): (u32, u32)) -> Image {
    let mut pixels = vec![0.0f32; (l * h * 4) as usize];
    let mut elements: Vec<(bool, u8, &TypeConstruction, Emprise)> = plan
        .elements
        .iter()
        .filter_map(|e| {
            let t = c.constructions().get(usize::from(e.genre.0))?;
            Some((t.par_dessus(), e.niveau, t, Emprise::de(t, PIVOT.offset(e.decalage), e.cap)))
        })
        .collect();
    // Le sol d'abord, les voiles en dernier.
    elements.sort_by_key(|x| (x.0, x.1));
    let pas = metres_par_pixel(elements.iter().map(|x| &x.3), (l, h));
    for (voile, _, t, e) in elements {
        let [r, v, b, _] = couleur(t).to_srgba().to_f32_array();
        let a = if voile { VOILE } else { 1.0 };
        let centre = PIVOT.vector_to(e.centre);
        // Pixels du carré qui contient l'emprise ; la ligne 0 est au nord.
        let demi = e.demi[0].hypot(e.demi[1]) / pas + 1.0;
        let (x, y) = (l as f32 / 2.0 + centre[0] / pas, h as f32 / 2.0 - centre[1] / pas);
        let bornes = |m: f32, max: u32| (m - demi).max(0.0) as u32..((m + demi).max(0.0) as u32 + 1).min(max);
        for j in bornes(y, h) {
            for i in bornes(x, l) {
                let ici = [(i as f32 + 0.5 - l as f32 / 2.0) * pas, (h as f32 / 2.0 - j as f32 - 0.5) * pas];
                // Un quart de pixel de marge : un mur plus mince qu'un pixel reste continu.
                if e.contient(PIVOT.offset(ici), pas * 0.25) {
                    let k = ((j * l + i) * 4) as usize;
                    let dessous = pixels[k + 3] * (1.0 - a);
                    for (x, neuf) in pixels[k..k + 3].iter_mut().zip([r, v, b]) {
                        *x = (neuf * a + *x * dessous) / (a + dessous);
                    }
                    pixels[k + 3] = a + dessous;
                }
            }
        }
    }
    Image::new(
        Extent3d { width: l, height: h, depth_or_array_layers: 1 },
        TextureDimension::D2,
        pixels.iter().map(|x| (x * 255.0).round() as u8).collect(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// Ce que coûte le plan entier : (ressource, quantité, portée des matériaux la plus courte de ceux
/// qui la demandent).
fn cout(types: &[(u16, &TypeConstruction, usize)]) -> Vec<(IdRessource, f32, f32)> {
    let mut v: BTreeMap<IdRessource, (f32, f32)> = BTreeMap::new();
    for (_, t, n) in types {
        for (r, q) in &t.cout {
            let x = v.entry(*r).or_insert((0.0, f32::INFINITY));
            *x = (x.0 + q * *n as f32, x.1.min(t.portee_materiaux));
        }
    }
    v.into_iter().map(|(r, (q, p))| (r, q, p)).collect()
}

/// Travail du plan à plat (secondes d'un bâtisseur seul) : chaque élément prend sa durée à son minimum de
/// bâtisseurs.
fn travail(types: &[(u16, &TypeConstruction, usize)]) -> f32 {
    types.iter().map(|(_, t, n)| t.duree * f32::from(t.batisseurs_min) * *n as f32).sum()
}

/// Fiche du plan `plan` en main, posé sous la souris en `sous`, le joueur ayant choisi des unités de
/// types `choisies` (un par unité).
pub(super) fn lignes_plan(
    (c, textes): (&Catalogue, &Textes),
    plan: u16,
    sous: Option<&PlanPose>,
    depots: &[DepotVue],
    ici: Pos,
    choisies: &[u16],
) -> Vec<Ligne> {
    let Some(p) = c.plans().get(usize::from(plan)) else { return Vec::new() };
    let types = par_type(c, p);
    let mut l = vec![
        (textes.nom_plan(c, plan), String::new(), PAPIER),
        ("Éléments".to_owned(), format!("{} chantiers", p.elements.len()), DOUX),
    ];
    l.extend(types.iter().map(|(g, _, n)| (textes.nom_construction(c, *g), format!("{n}"), PAPIER)));
    l.push(("Coût total".to_owned(), "qté · à portée".to_owned(), DOUX));
    for (r, q, portee) in cout(&types) {
        let (dispo, couleur) = match a_portee(depots, ici, portee, r) {
            Some(d) => (nombre(d), if d >= q { PAPIER } else { KO }),
            None => ("aucun dépôt".to_owned(), KO),
        };
        l.push((textes.nom_ressource(c, r), format!("{} · {dispo}", nombre(q)), couleur));
    }
    let remblai: f32 = sous.map_or(0.0, |x| x.elements.iter().map(|e| e.remblai).sum());
    // Son travail, comme au serveur (`TypeConstruction::duree_sur`).
    let terrasse = |e: &Placement| c.constructions().get(usize::from(e.genre)).map_or(0.0, |t| t.remblai * e.remblai);
    let terre: f32 = sous.map_or(0.0, |x| x.elements.iter().map(terrasse).sum());
    if remblai > REMBLAI_DIT {
        let plus = duree(terre / EQUIPE);
        l.push(("Terre de remblai".to_owned(), format!("{} m³ · {plus} de plus", nombre(remblai)), PAPIER));
    }
    let travail = travail(&types) + terre;
    l.push(("Travail".to_owned(), format!("{} à {EQUIPE} bâtisseurs", duree(travail / EQUIPE)), PAPIER));
    // Qui sait tout bâtir ; les autres en bâtissent une partie.
    let mut tout: BTreeSet<u16> = types.first().map_or_else(BTreeSet::new, |x| metiers(x.1));
    let mut partie = BTreeSet::new();
    for (_, t, _) in &types {
        let m = metiers(t);
        tout.retain(|g| m.contains(g));
        partie.extend(m);
    }
    let noms: Vec<String> = tout.iter().map(|g| minuscule(&textes.nom_unite(c, *g))).collect();
    let noms = if noms.is_empty() { "plusieurs métiers".to_owned() } else { noms.join(", ") };
    l.push(("Bâtisseurs".to_owned(), noms, PAPIER));
    l.push(match choisies.iter().filter(|g| partie.contains(g)).count() {
        0 => ("Choisis".to_owned(), "aucun : il attendra qu'on en envoie".to_owned(), CUIVRE),
        n => ("Choisis".to_owned(), format!("{n} dans la sélection"), PAPIER),
    });
    // Ce que le plan a de murs de béton ou de conteneurs se lève.
    if types.iter().any(|x| x.1.levage) {
        let engin = |g: &&u16| c.unite(IdUnite(**g)).is_some_and(|u| u.vehicule.is_some());
        let leve = |g: &u16| types.iter().any(|(_, t, _)| t.levage && t.batisseurs.contains(&IdUnite(*g)));
        l.push(ligne_grue(choisies.iter().filter(engin).any(leve)));
    }
    if let Some((n @ 1.., raison)) = sous.map(PlanPose::impossibles) {
        l.push((format!("Impossibles ici : {n}. {}.", raison.unwrap_or_default()), String::new(), KO));
    }
    l
}

/// Unités qui savent bâtir ce type.
fn metiers(t: &TypeConstruction) -> BTreeSet<u16> {
    t.batisseurs.iter().map(|b| b.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constructions::tests::catalogue;
    use beta1_common::catalogue::{ElementPlan, IdConstruction};

    /// Un conteneur à l'ouest du pivot, un mur (axe est) au nord.
    fn plan() -> Plan {
        let e = |genre, decalage| ElementPlan { genre: IdConstruction(genre), decalage, cap: 0, niveau: 0 };
        Plan { id: "essai".into(), elements: vec![e(0, [-6.0, 0.0]), e(2, [0.0, 6.0]), e(2, [0.0, 7.0])] }
    }

    #[test]
    fn le_nord_est_en_haut() {
        let (c, p) = (catalogue(), plan());
        let image = vue_de_dessus(&c, &p, (40, 40));
        let octets = image.data.as_ref().unwrap();
        let plein = |i: usize, j: usize| octets[(j * 40 + i) * 4 + 3] == 255;
        // Le plus loin du pivot : le bout ouest du conteneur, à 9 m.
        let pas = MARGE_VUE * 18.0 / 40.0;
        let pixel = |x: f32, y: f32| ((20.0 + x / pas) as usize, (20.0 - y / pas) as usize);
        let vu = |x, y| {
            let (i, j) = pixel(x, y);
            plein(i, j)
        };
        assert!(vu(-6.0, 0.0) && vu(0.0, 6.0), "le conteneur à gauche, le mur en haut");
        assert!(!vu(6.0, 0.0) && !vu(0.0, -6.0) && !vu(0.0, 0.0));
    }

    #[test]
    fn cout_et_travail_de_tout_le_plan() {
        let c = catalogue();
        let mut contenu = c.contenu().constructions.clone();
        contenu[0].cout = vec![(IdRessource(1), 2.0)];
        contenu[2].cout = vec![(IdRessource(1), 5.0), (IdRessource(4), 1.0)];
        (contenu[2].portee_materiaux, contenu[2].batisseurs_min) = (50.0, 3);
        let types = [(0, &contenu[0], 1), (2, &contenu[2], 2)];
        assert_eq!(cout(&types), [(IdRessource(1), 12.0, 50.0), (IdRessource(4), 2.0, 50.0)]);
        // 60 s d'un bâtisseur, puis deux fois 60 s de trois.
        assert_eq!(travail(&types), 420.0);
        let n: Vec<(u16, usize)> = par_type(&c, &plan()).iter().map(|x| (x.0, x.2)).collect();
        assert_eq!(n, [(0, 1), (2, 2)]);
    }
}
