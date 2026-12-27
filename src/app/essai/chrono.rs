//! Temps passé dans chaque système du client, monde et rendu : les spans `system` de Bevy (fonction `chrono` de Cargo,
//! éteinte ailleurs), chronométrés à l'entrée et à la sortie, comme le profilage du serveur.
//!
//! wgpu ne dessine rien ici : ce qui se mesure est le travail du processeur. Des systèmes tournent côte à côte : la somme
//! de leurs temps dépasse celui de l'image.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bevy::log::BoxedLayer;
use bevy::log::tracing::field::{Field, Visit};
use bevy::log::tracing::{Subscriber, span};
use bevy::log::tracing_subscriber::Layer;
use bevy::log::tracing_subscriber::layer::Context;
use bevy::log::tracing_subscriber::registry::LookupSpan;
use bevy::prelude::App;

/// Systèmes donnés par le bilan : les plus coûteux.
const AFFICHES: usize = 25;
/// Systèmes de Bevy qui en font tourner d'autres : leur temps est celui de ces autres.
const ENVELOPPES: [&str; 5] =
    ["main_schedule::", "run_fixed_main_schedule", "renderer::render_system", "run_render_schedule", "camera_driver"];

/// Temps d'un système depuis le début du relevé.
#[derive(Default, Clone, Copy)]
struct Cumul {
    total: Duration,
    passages: u32,
    max: Duration,
}

static ALLUME: AtomicBool = AtomicBool::new(false);
static RELEVE: Mutex<Option<HashMap<Arc<str>, Cumul>>> = Mutex::new(None);

thread_local! {
    /// Systèmes en cours sur ce fil, le dernier entré à la fin : son entrée, et le temps qu'y ont pris les suivants. Un
    /// système qui attend ses tâches en laisse passer d'autres sur son fil.
    static EN_COURS: RefCell<Vec<(Instant, Duration)>> = const { RefCell::new(Vec::new()) };
}

fn releve() -> MutexGuard<'static, Option<HashMap<Arc<str>, Cumul>>> {
    RELEVE.lock().unwrap()
}

/// Chronomètre les systèmes du prochain client assemblé.
pub(crate) fn allumer() {
    ALLUME.store(true, Ordering::Relaxed);
}

/// Oublie ce qui précède.
pub(crate) fn vider() {
    *releve() = None;
}

/// Ce que le journal du client ajoute au sien.
pub(crate) fn couche(_: &mut App) -> Option<BoxedLayer> {
    ALLUME.load(Ordering::Relaxed).then(|| Box::new(Chronometre) as BoxedLayer)
}

struct Nom(Arc<str>);

/// Lit le champ `name` d'un span.
#[derive(Default)]
struct Visiteur(Option<String>);

impl Visit for Visiteur {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "name" {
            self.0 = Some(value.to_owned());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "name" && self.0.is_none() {
            self.0 = Some(format!("{value:?}").trim_matches('"').to_owned());
        }
    }
}

struct Chronometre;

impl<S> Layer<S> for Chronometre
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &span::Attributes<'_>, id: &span::Id, ctx: Context<'_, S>) {
        if attrs.metadata().name() != "system" {
            return;
        }
        let mut v = Visiteur::default();
        attrs.record(&mut v);
        if let (Some(nom), Some(s)) = (v.0, ctx.span(id))
            && !ENVELOPPES.iter().any(|e| nom.contains(e))
        {
            s.extensions_mut().replace(Nom(Arc::from(nom.replace("beta1_client::", ""))));
        }
    }

    fn on_enter(&self, id: &span::Id, ctx: Context<'_, S>) {
        if ctx.span(id).is_some_and(|s| s.extensions().get::<Nom>().is_some()) {
            EN_COURS.with_borrow_mut(|p| p.push((Instant::now(), Duration::ZERO)));
        }
    }

    fn on_exit(&self, id: &span::Id, ctx: Context<'_, S>) {
        let Some(s) = ctx.span(id) else { return };
        let Some(nom) = s.extensions().get::<Nom>().map(|n| n.0.clone()) else { return };
        let propre = EN_COURS.with_borrow_mut(|pile| {
            let (debut, autres) = pile.pop()?;
            let duree = debut.elapsed();
            if let Some(dessous) = pile.last_mut() {
                dessous.1 += duree;
            }
            Some(duree.saturating_sub(autres))
        });
        let Some(propre) = propre else { return };
        let mut r = releve();
        let c = r.get_or_insert_default().entry(nom).or_default();
        c.total += propre;
        c.passages += 1;
        c.max = c.max.max(propre);
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Durée des images (médiane, 99e centile, plus longue), puis les systèmes les plus coûteux du relevé, en Markdown.
pub(crate) fn bilan(titre: &str, images: &[Duration]) -> String {
    let mut triees = images.to_vec();
    triees.sort_unstable();
    let rang =
        |p: usize| triees.get((triees.len() * p / 100).min(triees.len().saturating_sub(1))).map_or(0.0, |d| ms(*d));
    let mut t = format!(
        "### {titre}\n\n{} images : médiane {:.2} ms, 99 % sous {:.2} ms, la plus longue {:.2} ms.\n\n",
        images.len(),
        rang(50),
        rang(99),
        rang(100)
    );
    let mut l: Vec<(Arc<str>, Cumul)> = releve().take().into_iter().flatten().collect();
    l.sort_by(|a, b| b.1.total.cmp(&a.1.total).then_with(|| a.0.cmp(&b.0)));
    let par_image = |d: Duration| ms(d) / images.len().max(1) as f64;
    let tous: Duration = l.iter().map(|(_, c)| c.total).sum();
    let _ = writeln!(
        t,
        "| Système ({} en tout, {:.2} ms par image) | ms par image | au plus |\n|---|---:|---:|",
        l.len(),
        par_image(tous)
    );
    for (nom, c) in l.iter().take(AFFICHES) {
        let _ = writeln!(t, "| `{nom}` | {:.3} | {:.2} |", par_image(c.total), ms(c.max));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::log::tracing;
    use bevy::log::tracing_subscriber::{layer::SubscriberExt, registry};

    /// Un système qui en laisse passer un autre ne compte que son temps à lui.
    #[test]
    fn chacun_son_temps() {
        let journal = registry().with(Chronometre);
        tracing::subscriber::with_default(journal, || {
            let systeme = |nom: &str| tracing::info_span!("system", name = nom);
            let (a, b) = (systeme("beta1_client::a"), systeme("b"));
            let enveloppe = systeme("bevy_app::main_schedule::Main::run_main");
            enveloppe.in_scope(|| {
                a.in_scope(|| b.in_scope(|| std::thread::sleep(Duration::from_millis(50))));
                b.in_scope(|| ());
            });
        });
        let r = releve().clone().unwrap();
        assert_eq!((r.len(), r["a"].passages, r["b"].passages), (2, 1, 2));
        assert!(r["b"].max >= Duration::from_millis(50) && r["a"].total < Duration::from_millis(50));

        let texte = bilan("Essai", &[2, 1, 9].map(Duration::from_millis));
        assert!(texte.contains("3 images : médiane 2.00 ms, 99 % sous 9.00 ms, la plus longue 9.00 ms"), "{texte}");
        let (premier, second) = (texte.find("| `b` |").unwrap(), texte.find("| `a` |").unwrap());
        assert!(premier < second, "{texte}");
        assert!(releve().is_none(), "le bilan repart de zéro");
    }
}
