//! Systèmes que rien n'ordonne et qui touchent la même donnée, l'un au moins pour l'écrire : lequel passe d'abord dépend
//! de la machine et de l'image. Bevy les relève en montant chaque planification ; leurs noms demandent la fonction
//! `chrono` de Cargo.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use bevy::ecs::component::ComponentId;
use bevy::ecs::schedule::{Schedules, SystemKey};
use bevy::prelude::World;

/// Une paire de systèmes, et ce qu'ils se disputent ; rien : le monde entier.
struct Paire {
    planification: String,
    systemes: [String; 2],
    donnees: Vec<String>,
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
