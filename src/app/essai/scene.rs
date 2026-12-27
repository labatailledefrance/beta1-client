//! Ce que la scène demande au rendu, à la fin d'une image : ses objets par matériau, combien se voient, combien ont changé
//! et sont à préparer de nouveau, combien attendent sans fin un matériau qui n'est pas prêt, et se réessaient à chaque
//! image.

use std::collections::BTreeMap;
use std::fmt::Write;

use bevy::pbr::PendingShadowQueues;
use bevy::render::camera::DirtySpecializations;

use super::*;

/// Matériaux donnés, les plus nombreux d'abord.
const AFFICHES: usize = 20;

/// Objets d'un matériau : tous, visibles, changés à cette image, en attente dans les ombres.
type Comptes = [usize; 4];

/// Le matériau de l'objet `e`, sans son chemin.
fn materiau(m: &World, e: Entity) -> String {
    let composants = m.inspect_entity(e).into_iter().flatten().map(|(_, c)| c.name().to_string());
    let nom = composants.into_iter().find_map(|n| Some(n.split_once("MeshMaterial3d<")?.1.to_owned()));
    let nom = nom.unwrap_or_else(|| "?".to_owned());
    // « a::Etendu<b::Base, c::Extension> » : le dernier dit de quoi il s'agit.
    nom.trim_end_matches('>').rsplit("::").next().unwrap_or_default().to_owned()
}

/// Les comptes de la scène, les matériaux les plus portés d'abord.
fn comptes(b: &Banc) -> Vec<(String, Comptes)> {
    let (m, rendu) = (b.monde(), b.app.sub_app(RenderApp).world());
    let mut par_materiau: BTreeMap<String, Comptes> = BTreeMap::new();
    let mut compter = |e: Entity, quoi: usize| par_materiau.entry(materiau(m, e)).or_default()[quoi] += 1;
    let mut objets = m.try_query_filtered::<(Entity, &ViewVisibility), With<Mesh3d>>().unwrap();
    for (e, visible) in objets.iter(m) {
        compter(e, 0);
        if visible.get() {
            compter(e, 1);
        }
    }
    for e in &rendu.resource::<DirtySpecializations>().changed_renderables {
        compter(e.id(), 2);
    }
    for file in rendu.resource::<PendingShadowQueues>().values() {
        file.current_frame.iter().for_each(|(_, e)| compter(e.id(), 3));
    }
    let mut l: Vec<(String, Comptes)> = par_materiau.into_iter().collect();
    l.sort_by_key(|(_, c)| std::cmp::Reverse(c[0]));
    l
}

/// Matériaux portés par beaucoup d'objets, dont la plupart ont changé à cette image. Il ne devrait pas y en avoir : le
/// rendu les prépare de nouveau un par un, souvent parce que leur matériau commun s'écrit à chaque image.
pub(super) fn refaits(b: &Banc) -> Vec<(String, Comptes)> {
    comptes(b).into_iter().filter(|(_, [tous, _, changes, _])| *tous >= 50 && changes * 2 > *tous).collect()
}

/// Éléments d'un arbre d'interface à partir duquel il se nomme ; les autres se comptent ensemble.
const ARBRE: usize = 10;

/// Les arbres de l'interface, cachés compris, les plus fournis d'abord : un de leurs textes, et leurs éléments.
fn arbres(m: &World) -> Vec<(String, usize)> {
    let mut noeuds = m.try_query_filtered::<(Entity, Option<&Text>), With<ComputedNode>>().unwrap();
    let mut parents = m.try_query::<&ChildOf>().unwrap();
    let parents = parents.query(m);
    let mut par_racine: BTreeMap<Entity, (String, usize)> = BTreeMap::new();
    for (e, texte) in noeuds.iter(m) {
        let (nom, n) = par_racine.entry(parents.root_ancestor(e)).or_default();
        *n += 1;
        if let Some(t) = texte.filter(|_| nom.is_empty()) {
            *nom = t.0.lines().next().unwrap_or_default().to_owned();
        }
    }
    let (mut v, petits): (Vec<_>, Vec<_>) = par_racine.into_values().partition(|(_, n)| *n >= ARBRE);
    v.push((format!("{} petits", petits.len()), petits.iter().map(|(_, n)| n).sum()));
    v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    v
}

/// Les comptes de la scène, en Markdown.
pub(super) fn bilan(b: &Banc) -> String {
    let l = comptes(b);
    let mut t = String::from("| Matériau | objets | visibles | changés | en attente |\n|---|---:|---:|---:|---:|\n");
    for (nom, [tous, visibles, changes, attente]) in l.iter().take(AFFICHES) {
        let _ = writeln!(t, "| `{nom}` | {tous} | {visibles} | {changes} | {attente} |");
    }
    // L'interface se met en page à chaque image, éléments cachés compris.
    let mut noeuds = b.monde().try_query::<(&InheritedVisibility, &ComputedNode, Has<Text>)>().unwrap();
    let [mut tous, mut visibles, mut textes] = [0; 3];
    for (visible, noeud, texte) in noeuds.iter(b.monde()) {
        let visible = visible.get() && !noeud.is_empty();
        (tous, visibles, textes) = (tous + 1, visibles + usize::from(visible), textes + usize::from(texte));
    }
    let _ = writeln!(t, "\nInterface : {tous} éléments, dont {textes} textes ; {visibles} visibles.");
    let arbres = arbres(b.monde()).into_iter().map(|(nom, n)| format!("« {nom} » {n}"));
    let _ = writeln!(t, "\nPar arbre : {}.", arbres.collect::<Vec<_>>().join(", "));
    t
}
