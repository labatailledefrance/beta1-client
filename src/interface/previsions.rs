//! Menu **Prévisions** de la barre des affichages (A-11, F8) : la météo des prochaines heures au
//! centre de la vue, envoyée par le serveur, puis l'annuaire des marées de la côte la plus proche et
//! la lune, calculés ici ([`crate::annuaire`]). On planifie sur les marées à deux semaines, sur la
//! météo à deux jours.

use beta1_common::geo::TileId;
use beta1_common::heure::a_l_heure;
use beta1_common::marees::PORTEE_COTE;
use beta1_common::protocol::{MeteoLocale, PrevisionVue};
use bevy::prelude::*;

use super::barre::{Contenu, MenuBarre, MenuOuvert};
use crate::annuaire::{Annuaire, Jour, phase};
use crate::app::VueRes;
use crate::charte::*;
use crate::ciel::{self, date_locale};
use crate::nombres::nombre;
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Largeur du menu, et de ses colonnes : date, heure, chaque pleine ou basse mer, marnage, lune (px).
pub(super) const LARGEUR: f32 = 880.0;
const DATE: f32 = 100.0;
const HEURE: f32 = 60.0;
const ETALE: f32 = 118.0;
const MARNAGE: f32 = 130.0;
const LUNE: f32 = 150.0;
/// Pleines et basses mers d'un jour au plus.
const ETALES: usize = 4;
/// Une heure (ms) : l'annuaire est refait à chaque heure, pour changer de jour.
const UNE_HEURE: i64 = 3_600_000;
/// Heures d'une ligne de météo : une échéance sur trois, aux heures rondes de la journée.
const TRANCHE: i64 = 3;

/// Ce que montre le menu, et la tile visée et l'heure pour lesquelles l'annuaire est fait.
pub(super) struct Montre {
    ici: (TileId, i64),
    meteo: PrevisionVue,
    /// `None` : marées pas encore lues ; `Some(None)` : aucune côte à portée.
    marees: Option<Option<Annuaire>>,
}

/// Refait le contenu quand la prévision, la tile visée ou l'heure change, menu ouvert seulement.
pub(super) fn montrer(
    mut commands: Commands,
    ouvert: Res<MenuOuvert>,
    (state, vue, terrain): (Res<StateRes>, Res<VueRes>, Res<Terrain>),
    contenus: Query<(Entity, &Contenu)>,
    mut montre: Local<Option<Montre>>,
) {
    let (Some(MenuBarre::Previsions), Some(v), Some(ms)) = (ouvert.0, &vue.0, state.0.heure(0.0)) else { return };
    let (ici, meteo) = ((v.centre.tile, ms.div_euclid(UNE_HEURE)), &state.0.prevision);
    // Tant que les marées ne sont pas lues, on redemande à chaque image.
    if montre.as_ref().is_some_and(|m| m.ici == ici && m.marees.is_some() && m.meteo == *meteo) {
        return;
    }
    let marees = terrain.marees().map(|m| Annuaire::de(m, v.centre, ms));
    let zone = v.zone();
    let pareil = |m: &Montre| m.ici.0.zone() == zone && m.meteo == *meteo && m.marees == marees;
    if !montre.as_ref().is_some_and(pareil) {
        let Some((e, _)) = contenus.iter().find(|(_, c)| c.0 == MenuBarre::Previsions) else { return };
        commands.entity(e).despawn_children().with_children(|p| {
            ecrire_meteo(p, zone, meteo);
            ecrire_marees(p, marees.as_ref());
        });
    }
    *montre = Some(Montre { ici, meteo: meteo.clone(), marees });
}

/// Une case d'une ligne, large de `largeur`.
fn case(l: &mut ChildSpawnerCommands, largeur: f32, t: impl Into<String>, couleur: Color) {
    l.spawn(Node { width: px(largeur), flex_shrink: 0.0, ..default() }).with_child(texte(t, 17.0, couleur));
}

fn ligne(p: &mut ChildSpawnerCommands, cases: impl FnOnce(&mut ChildSpawnerCommands)) {
    p.spawn(Node { align_items: AlignItems::Baseline, ..default() }).with_children(cases);
}

/// « 14:00 », heure légale de la zone.
fn heure(zone: u8, ms: i64) -> String {
    ciel::heure_locale(zone, ms).replace(" h ", ":")
}

/// Le temps d'une tranche : celui de sa première heure, avec ses plus fortes pluie, neige et rafales, ses plus hautes
/// vagues et son plafond le plus bas.
fn resumer(heures: &[MeteoLocale]) -> Option<MeteoLocale> {
    let pire = |mut a: MeteoLocale, b: &MeteoLocale| {
        (a.pluie, a.neige, a.rafales) = (a.pluie.max(b.pluie), a.neige.max(b.neige), a.rafales.max(b.rafales));
        (a.vagues, a.plafond) = (a.vagues.max(b.vagues), a.plafond.min(b.plafond));
        a
    };
    let (premiere, suite) = heures.split_first()?;
    Some(suite.iter().fold(*premiere, pire))
}

/// Tranches d'une prévision, de l'heure qu'il est à la dernière échéance : (début, temps). Elles
/// commencent aux heures légales multiples de [`TRANCHE`], sauf la première.
fn tranches(zone: u8, v: &PrevisionVue) -> Vec<(i64, MeteoLocale)> {
    let n = v.echeances.len();
    let ronde = |k: usize| {
        let minuit = a_l_heure(zone, v.heure(k), 0.0);
        ((v.heure(k) - minuit) / UNE_HEURE) % TRANCHE == 0
    };
    let debuts: Vec<usize> = (0..n).filter(|&k| k == 0 || ronde(k)).collect();
    let fins = debuts.iter().skip(1).copied().chain([n]);
    debuts.iter().zip(fins).filter_map(|(&a, b)| Some((v.heure(a), resumer(v.echeances.get(a..b)?)?))).collect()
}

fn ecrire_meteo(p: &mut ChildSpawnerCommands, zone: u8, v: &PrevisionVue) {
    p.spawn(titre("Météo", 19.0));
    if v.echeances.is_empty() {
        p.spawn(texte("Aucune prévision pour ce lieu.", 17.0, DOUX));
        return;
    }
    let mut jour = String::new();
    for (ms, m) in tranches(zone, v) {
        let date = date_locale(zone, ms);
        ligne(p, |l| {
            case(l, DATE, if date == jour { String::new() } else { date.clone() }, PAPIER);
            case(l, HEURE, heure(zone, ms), DOUX);
            l.spawn(texte(ciel::resume(&m), 17.0, PAPIER));
        });
        jour = date;
    }
    let calcul = format!("{} à {}", date_locale(zone, v.run), heure(zone, v.run));
    p.spawn(texte(format!("Au centre de la vue. Prévision de Météo-France calculée {calcul}."), 15.0, DOUX));
}

fn ecrire_marees(p: &mut ChildSpawnerCommands, a: Option<&Option<Annuaire>>) {
    p.spawn(titre("Marées et lune", 19.0));
    let a = match a {
        Some(Some(a)) => a,
        Some(None) => {
            let portee = crate::commandement::distance(PORTEE_COTE);
            p.spawn(texte(format!("Aucune côte à moins de {portee} de la vue."), 17.0, DOUX));
            return;
        }
        None => {
            p.spawn(texte("Marées inconnues pour l'instant.", 17.0, DOUX));
            return;
        }
    };
    let ou = match a.distance {
        d if d < 1000.0 => "Ici".to_owned(),
        d => format!("Côte la plus proche, à {}", crate::commandement::distance(d)),
    };
    p.spawn(texte(format!("{ou}. PM : pleine mer, BM : basse mer."), 17.0, DOUX));
    let vive = a.vive_eau();
    for (k, j) in a.jours.iter().enumerate() {
        ecrire_jour(p, a.tile.zone(), j, vive == Some(k));
    }
    p.spawn(texte("Hauteurs au-dessus des plus basses mers. Vive-eau : les plus grandes marées.", 15.0, DOUX));
}

/// Un jour de l'annuaire : ses pleines et basses mers, son marnage, la lune.
fn ecrire_jour(p: &mut ChildSpawnerCommands, zone: u8, j: &Jour, vive_eau: bool) {
    ligne(p, |l| {
        case(l, DATE, date_locale(zone, j.debut), PAPIER);
        for k in 0..ETALES {
            let Some(e) = j.etales.get(k) else {
                case(l, ETALE, "", DOUX);
                continue;
            };
            let (nom, couleur) = if e.pleine { ("PM", AMI) } else { ("BM", PAPIER) };
            case(l, ETALE, format!("{nom} {}  {} m", heure(zone, e.quand), nombre(e.hauteur)), couleur);
        }
        let marque = if vive_eau { ", vive-eau" } else { "" };
        case(l, MARNAGE, format!("{} m{marque}", nombre(j.marnage())), PAPIER);
        case(l, LUNE, phase(&j.lune), DOUX);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Midi UTC, un 9 décembre : 13 h en métropole.
    const MIDI: i64 = 1_796_817_600_000;

    #[test]
    fn la_meteo_par_tranches_de_trois_heures() {
        let mut echeances = vec![MeteoLocale::CALME; 8];
        // Une averse à 16 h, une rafale à 17 h : dans la tranche de 15 h.
        echeances[3].pluie = 50;
        echeances[4].rafales = 40;
        (echeances[3].vagues, echeances[4].plafond) = (30, 10);
        let v = PrevisionVue { run: MIDI, debut: MIDI, pas: UNE_HEURE as u32, echeances };
        let t = tranches(0, &v);
        let heures: Vec<String> = t.iter().map(|x| heure(0, x.0)).collect();
        assert_eq!(heures, ["13:00", "15:00", "18:00"]);
        assert_eq!(t[0].1, MeteoLocale::CALME);
        assert_eq!((t[1].1.pluie, t[1].1.rafales), (50, 40));
        assert_eq!((t[1].1.vagues, t[1].1.plafond_m()), (30, Some(200.0)));
        assert_eq!(t[2].1, MeteoLocale::CALME);
        assert!(tranches(0, &PrevisionVue::AUCUNE).is_empty());
    }

    #[test]
    fn les_colonnes_tiennent_dans_le_menu() {
        // Marge intérieure du panneau et barre de défilement déduites.
        assert!(DATE + ETALE * ETALES as f32 + MARNAGE + LUNE <= LARGEUR - 28.0);
    }
}
