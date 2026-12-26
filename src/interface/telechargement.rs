//! Onglet « Données » du menu d'options, en partie : télécharger d'avance le département que l'on regarde
//! ([`crate::prechargement`], C-04), et voir où il en est.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::tile::codes::commune_insee;

use super::options::{Menu, bouton};
use crate::app::{DonneesRes, VueRes};
use crate::charte::*;
use crate::communes::CommunesRes;
use crate::departements;
use crate::prechargement::{Commande, Etat, Prechargement, taille};
use crate::terrain::Terrain;

/// Largeur de la barre d'avancement (px).
const BARRE: f32 = 640.0;

/// Un bouton de l'onglet.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Clic {
    Telecharger,
    Arreter,
}

/// Où l'on regarde, et ce que le serveur y publie.
#[derive(SystemParam)]
pub(super) struct Ici<'w> {
    vue: Res<'w, VueRes>,
    communes: Option<Res<'w, CommunesRes>>,
    terrain: Res<'w, Terrain>,
    donnees: Res<'w, DonneesRes>,
}

impl Ici<'_> {
    /// Département de la commune la plus proche du point visé (`D029`).
    fn departement(&self) -> Option<String> {
        let centre = self.vue.0.as_ref()?.centre;
        departements::de_la_commune(&commune_insee(self.communes.as_ref()?.lues()?.proche(centre)?.code))
    }

    /// Adresses de ses paquets de tiles.
    fn paquets(&self, departement: &str) -> Vec<String> {
        let Some(p) = &self.donnees.0.publications else { return Vec::new() };
        self.terrain.paquets_de(departement).iter().map(|chemin| p.url_tiles(chemin)).collect()
    }
}

/// Clic sur un bouton de l'onglet.
pub(super) fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    menu: Res<Menu>,
    clics: Query<(&Clic, &RelativeCursorPosition, &InheritedVisibility)>,
    ici: Ici,
    mut commandes: MessageWriter<Commande>,
) {
    if !menu.ouvert || !souris.just_pressed(MouseButton::Left) {
        return;
    }
    let Some((clic, _, _)) = clics.iter().find(|(_, r, v)| v.get() && r.cursor_over()) else { return };
    let telecharger = |departement: String| {
        let urls = ici.paquets(&departement);
        Commande::Telecharger { departement, urls }
    };
    let commande = match clic {
        Clic::Arreter => Some(Commande::Arreter),
        Clic::Telecharger => ici.departement().map(telecharger),
    };
    commandes.write_batch(commande);
}

/// Ce que dit la ligne du téléchargement demandé en dernier.
fn avancement(nom: &str, etat: &Etat) -> String {
    match etat {
        Etat::Mesure { lus, sur } => format!("{nom} : lecture de l'index, {lus} sur {sur}."),
        Etat::Tiles { faits, sur } => {
            let part = (etat.part() * 100.0).floor();
            format!("{nom} : {part} %, {} sur {}.", taille(*faits), taille(*sur))
        }
        Etat::Fini(octets) => format!("{nom} : tout est là, {}.", taille(*octets)),
        Etat::Arrete => format!("{nom} : arrêté. Ce qui est déjà téléchargé reste."),
        Etat::Echec(e) => format!("{nom} : interrompu ({e}). Ce qui est déjà téléchargé reste."),
    }
}

/// Contenu de l'onglet.
pub(super) fn onglet(c: &mut ChildSpawnerCommands, p: &Prechargement, ici: &Ici) {
    let nom = |d: &str| departements::nom(d).map_or_else(|| d.to_owned(), str::to_owned);
    c.spawn(texte(
        "Un département téléchargé d'avance s'affiche ensuite sans attendre : relief, routes, bâtiments, végétation.",
        18.0,
        DOUX,
    ));
    c.spawn(texte(
        "Il pèse souvent plus d'un gigaoctet, gardé dans le cache jusqu'à la prochaine publication des données.",
        18.0,
        DOUX,
    ));
    let en_cours = p.etat().filter(|(_, e)| e.en_cours());
    c.spawn(Node { column_gap: px(12), align_items: AlignItems::Center, ..default() }).with_children(|l| {
        let Some(d) = ici.departement() else {
            l.spawn(texte("Aucun département sous la caméra.", 19.0, PAPIER));
            return;
        };
        l.spawn((
            Node { width: px(420), ..default() },
            children![texte(format!("Vous regardez : {}", nom(&d)), 19.0, PAPIER)],
        ));
        if en_cours.is_some_and(|(x, _)| x == d) {
            return;
        }
        if ici.paquets(&d).is_empty() {
            l.spawn(texte("ce serveur n'en publie pas le relief", 18.0, DOUX));
        } else {
            let libelle = if en_cours.is_some() { "Télécharger à la place" } else { "Télécharger" };
            l.spawn(bouton(Clic::Telecharger, libelle.to_owned(), 0.0, false));
        }
    });
    let Some((d, etat)) = p.etat() else { return };
    c.spawn(texte(avancement(&nom(d), etat), 19.0, PAPIER));
    if etat.en_cours() {
        c.spawn(Node { column_gap: px(12), align_items: AlignItems::Center, ..default() }).with_children(|l| {
            l.spawn((
                Node { width: px(BARRE), height: px(14), border: UiRect::all(px(1)), ..default() },
                BorderColor::all(TRAIT),
                children![(
                    Node { width: percent(etat.part() * 100.0), height: percent(100), ..default() },
                    BackgroundColor(AMI),
                )],
            ));
            l.spawn(bouton(Clic::Arreter, "Arrêter".to_owned(), 0.0, false));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ou_en_est_le_departement() {
        let dit = |e: Etat| avancement("Finistère", &e);
        assert_eq!(dit(Etat::Mesure { lus: 3, sur: 40 }), "Finistère : lecture de l'index, 3 sur 40.");
        let tiles = Etat::Tiles { faits: 650_000_000, sur: 1_300_000_000 };
        assert_eq!(dit(tiles), "Finistère : 50 %, 650 Mo sur 1,3 Go.");
        assert_eq!(dit(Etat::Fini(1_300_000_000)), "Finistère : tout est là, 1,3 Go.");
        assert!(dit(Etat::Echec("HTTP 404".to_owned())).contains("(HTTP 404)"));
    }
}
