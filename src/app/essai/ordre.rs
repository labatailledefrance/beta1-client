//! Systèmes que rien n'ordonne et qui touchent la même donnée, l'un au moins pour l'écrire : lequel passe d'abord dépend
//! de la machine et de l'image. Bevy les relève en montant chaque planification ; leurs noms demandent la fonction
//! `chrono` de Cargo. C'est un relevé, sauf pour l'état reçu et la vue, que chaque image écrit avant que les autres les
//! lisent ([`crate::etapes`]) : là, aucune paire ne passe.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use bevy::ecs::component::ComponentId;
use bevy::ecs::schedule::{Schedules, SystemKey};
use bevy::prelude::{Resource, World};

use crate::app::VueRes;
use crate::state::StateRes;

/// Une paire de systèmes, et ce qu'ils se disputent ; rien : le monde entier.
struct Paire {
    planification: String,
    systemes: [String; 2],
    donnees: Vec<String>,
}

/// Rien n'écrit l'état reçu ni la vue sans ordre avec ceux qui les lisent.
pub(crate) fn verifier(titre: &str, monde: &World) {
    let v = [disputes::<StateRes>(monde), disputes::<VueRes>(monde)].concat();
    assert!(
        v.is_empty(),
        "{titre} : {} paires de systèmes se disputent l'état reçu ou la vue sans ordre entre eux ; leur étape est dans \
         `etapes`, et leurs noms dans l'`ordre.md` du workflow `banc`\n{}",
        v.len(),
        v.join("\n")
    );
}

/// Les paires sans ordre qui se disputent `T`.
fn disputes<T: Resource>(monde: &World) -> Vec<String> {
    let id = monde.component_id::<T>().expect("une ressource du client");
    let mut v = Vec::new();
    for (label, planification) in monde.resource::<Schedules>().iter() {
        let Ok(systemes) = planification.systems() else { continue };
        let noms: HashMap<SystemKey, String> = systemes.map(|(k, s)| (k, s.name().to_string())).collect();
        let nom = |k| noms.get(k).map_or("?", String::as_str);
        let paires = planification.graph().conflicting_systems().iter().filter(|(.., donnees)| donnees.contains(&id));
        v.extend(paires.map(|(a, b, _)| format!("{label:?} : {} et {}", nom(a), nom(b))));
    }
    v
}

/// Les paires sans ordre de `monde` dont un système au moins est du client : celles de Bevy sont à Bevy.
fn paires(monde: &World) -> Vec<Paire> {
    let mut v = Vec::new();
    for (label, planification) in monde.resource::<Schedules>().iter() {
        // Montée, une planification a sorti ses systèmes du graphe ; une autre n'a jamais tourné, et rien relevé.
        let Ok(systemes) = planification.systems() else { continue };
        let noms: HashMap<SystemKey, String> = systemes.map(|(k, s)| (k, s.name().to_string())).collect();
        for (a, b, donnees) in planification.graph().conflicting_systems().iter() {
            let (Some(a), Some(b)) = (noms.get(a), noms.get(b)) else { continue };
            if ![a, b].iter().any(|s| s.contains("beta1_client")) {
                continue;
            }
            let mut systemes = [a.clone(), b.clone()];
            systemes.sort();
            let nom = |id: &ComponentId| monde.components().get_name(*id).map_or("?".into(), |n| n.to_string());
            let mut donnees: Vec<String> = donnees.iter().map(nom).collect();
            donnees.sort();
            v.push(Paire { planification: format!("{label:?}"), systemes, donnees });
        }
    }
    v.sort_by(|a, b| (&a.planification, &a.systemes).cmp(&(&b.planification, &b.systemes)));
    v
}

/// Le relevé d'un monde, en Markdown : combien par planification et par donnée, puis chaque paire.
pub(crate) fn bilan(titre: &str, monde: &World) -> String {
    let v = paires(monde);
    let mut par_planification: BTreeMap<&str, usize> = BTreeMap::new();
    let mut par_donnee: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &v {
        *par_planification.entry(&p.planification).or_default() += 1;
        if p.donnees.is_empty() {
            *par_donnee.entry("le monde entier").or_default() += 1;
        }
        for d in &p.donnees {
            *par_donnee.entry(d).or_default() += 1;
        }
    }
    let mut par_donnee: Vec<(&str, usize)> = par_donnee.into_iter().collect();
    par_donnee.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let mut t = format!("## {titre} : {} paires de systèmes sans ordre\n\n", v.len());
    for (p, n) in par_planification {
        let _ = writeln!(t, "- {p} : {n}");
    }
    t.push_str("\n| Donnée | Paires |\n|---|---:|\n");
    for (d, n) in par_donnee {
        let _ = writeln!(t, "| `{d}` | {n} |");
    }
    t.push_str("\n### Paires\n\n");
    for p in &v {
        let [a, b] = &p.systemes;
        let _ = writeln!(t, "- {} ; {a} ; {b} ; {}", p.planification, p.donnees.join(", "));
    }
    t
}
