//! Les films des tutoriels, pris au serveur de données : celui de la page qu'on lit, et celui de la suivante, pour qu'il
//! soit là quand on la tourne. Les autres sont oubliés ; le cache sur disque les garde.

use std::sync::Arc;

use beta1_common::asset::{IdAsset, Place};
use bevy::prelude::*;

use super::lecture::Lecture;
use super::{etapes, tutoriels};
use crate::donnees::DonneesRes;
use crate::reseau::Requetes;
use crate::state::{ClientState, StateRes};
use crate::tutoriels::film::Film;

/// Où en est un film.
#[derive(Debug)]
pub(in crate::interface) enum Etat {
    /// Demandé, sous ce numéro.
    Demande(u32),
    Recu(Arc<Film>),
    /// Absent de la publication, ou illisible.
    Absent,
}

/// Numéro d'une demande.
#[derive(Clone, Copy)]
pub(in crate::interface) struct ReqFilm(u32);

#[derive(Resource, Default)]
pub(in crate::interface) struct Films {
    connus: Vec<(String, Etat)>,
    demandes: u32,
}

impl Films {
    pub fn etat(&self, film: &str) -> Option<&Etat> {
        self.connus.iter().find(|(nom, _)| nom == film).map(|(_, e)| e)
    }

    /// Ne garde que ces films ; rend le numéro et le nom de ceux qu'il faut demander.
    fn garder(&mut self, voulus: &[String]) -> Vec<(u32, String)> {
        self.connus.retain(|(nom, _)| voulus.contains(nom));
        let mut v = Vec::new();
        for nom in voulus {
            if self.etat(nom).is_none() {
                self.demandes += 1;
                self.connus.push((nom.clone(), Etat::Demande(self.demandes)));
                v.push((self.demandes, nom.clone()));
            }
        }
        v
    }

    /// Une réponse ; celle d'un film oublié ne sert plus.
    fn recevoir(&mut self, numero: u32, octets: Result<Vec<u8>, String>) {
        let sien = |e: &Etat| matches!(e, Etat::Demande(n) if *n == numero);
        let Some((nom, etat)) = self.connus.iter_mut().find(|(_, e)| sien(e)) else { return };
        *etat = match octets.and_then(Film::lire) {
            Ok(film) => Etat::Recu(Arc::new(film)),
            Err(e) => {
                warn!("film « {nom} » : {e}");
                Etat::Absent
            }
        };
    }

    /// Ce film est là.
    #[cfg(test)]
    pub fn poser(&mut self, nom: &str, film: Film) {
        self.connus.push((nom.to_owned(), Etat::Recu(Arc::new(film))));
    }
}

/// Le film de la page, puis celui de la suivante.
fn voulus(s: &ClientState, lecture: &Lecture) -> Vec<String> {
    let liste = tutoriels(s);
    let pages = [Some((lecture.tutoriel, lecture.etape)), lecture.apres(&etapes(s))];
    let film = |(t, e): (usize, usize)| Some(liste.get(t)?.etapes.get(e)?.film.clone());
    pages.into_iter().flatten().filter_map(film).collect()
}

/// Demande les films qu'il faut, et range ceux qui arrivent.
pub(in crate::interface) fn charger(
    (lecture, state, donnees): (Res<Lecture>, Res<StateRes>, Res<DonneesRes>),
    requetes: NonSend<Requetes<ReqFilm>>,
    mut films: ResMut<Films>,
) {
    for (ReqFilm(n), reponse) in requetes.drain() {
        films.recevoir(n, reponse.map(|r| r.octets).map_err(|e| e.to_string()));
    }
    let Some(p) = &donnees.0.publications else { return };
    let voulus = if lecture.ouvert { voulus(&state.0, &lecture) } else { Vec::new() };
    for (n, film) in films.garder(&voulus) {
        match IdAsset::lire(&film) {
            // Celui qu'on attend passe devant.
            Some(id) if voulus.first() == Some(&film) => {
                requetes.get_essentiel(ReqFilm(n), &p.url_assets(&id.chemin(Place::Film)));
            }
            Some(id) => requetes.get_en_file(ReqFilm(n), &p.url_assets(&id.chemin(Place::Film))),
            None => films.recevoir(n, Err("nom refusé".to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seuls_la_page_et_la_suivante_restent() {
        let mut f = Films::default();
        let noms = |v: &[&str]| v.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        assert_eq!(f.garder(&noms(&["a", "b"])).len(), 2);
        assert!(f.garder(&noms(&["a", "b"])).is_empty(), "demandés une seule fois");
        assert_eq!(f.garder(&noms(&["b", "c"])), [(3, "c".to_owned())]);
        f.recevoir(1, Ok(Vec::new()));
        assert!(f.etat("a").is_none(), "oublié : sa réponse se perd");
        f.recevoir(2, Ok(b"pas un film".to_vec()));
        assert!(matches!(f.etat("b"), Some(Etat::Absent)));
        assert!(matches!(f.etat("c"), Some(Etat::Demande(3))));
        // Revenir à la page le redemande.
        f.garder(&[]);
        assert_eq!(f.garder(&noms(&["b"])), [(4, "b".to_owned())]);
    }

    #[test]
    fn le_meme_film_deux_fois_ne_se_demande_qu_une() {
        let mut f = Films::default();
        assert_eq!(f.garder(&["a".to_owned(), "a".to_owned()]).len(), 1);
    }
}
