//! L'écran d'ouverture à l'écran : l'avis, puis les organismes, en fondu, une fois les polices reçues.

use bevy::prelude::*;

use super::{ATTENTE_MAX, AVIS, SOURCES, TENUE_AVIS, TITRE_AVIS, opacite, passer};
use crate::donnees::DonneesRes;
use crate::lancement::{Lancement, Mode, ServeurRes};
use crate::polices::PolicesRecues;
use crate::state::{ConnectionStatus, StateRes};

/// Où en est l'écran d'ouverture.
#[derive(Resource, Default)]
pub(crate) struct OuvertureRes {
    /// Instant où l'avis s'est affiché, avant les organismes.
    avis: Option<f32>,
    /// Instant de l'ouverture des organismes, recalé quand le joueur passe l'écran.
    debut: Option<f32>,
    /// Écran fermé, une fois pour toutes : l'écran de chargement prend la suite.
    pub(crate) fini: bool,
}

/// Écran d'ouverture : racine opaque, posée dès la première image.
#[derive(Component)]
pub(crate) struct Ouverture;

/// Texte de l'écran d'ouverture, et sa couleur pleine : son opacité suit le fondu.
#[derive(Component)]
pub(crate) struct Fondu(Color);

/// Écran d'ouverture : s'ouvre une fois les polices là (rien ne s'affiche
/// avant dans une autre police), fond, se passe d'une touche ou d'un clic ; une erreur
/// (données, connexion) l'abrège, pour que l'écran de chargement la montre.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ouverture(
    mut commands: Commands,
    mut ouv: ResMut<OuvertureRes>,
    donnees: Res<DonneesRes>,
    state: Res<StateRes>,
    temps: Res<Time>,
    clavier: Res<ButtonInput<KeyCode>>,
    souris: Res<ButtonInput<MouseButton>>,
    racine: Query<Entity, With<Ouverture>>,
    mut fondus: Query<(&Fondu, &mut TextColor)>,
    (mode, serveur, polices): (Res<Mode>, Res<ServeurRes>, Res<PolicesRecues>),
) {
    if ouv.fini {
        return;
    }
    let maintenant = temps.elapsed_secs();
    let erreur = donnees.0.erreur.is_some()
        || matches!(state.0.status, ConnectionStatus::Rejected(_) | ConnectionStatus::Closed(_));
    let fermer = |commands: &mut Commands, ouv: &mut OuvertureRes| {
        ouv.fini = true;
        for e in &racine {
            commands.entity(e).despawn();
        }
    };
    let Some(debut) = ouv.debut else {
        // L'éditeur, le retour au menu d'une partie et sa reprise passent l'écran dès les polices reçues.
        let sans = *mode == Mode::Editeur
            || matches!(serveur.lancement, Lancement::Menu { ouverture: false, .. } | Lancement::Reprise(_));
        if erreur || (ouv.avis.is_none() && maintenant > ATTENTE_MAX) || (sans && polices.pretes()) {
            fermer(&mut commands, &mut ouv);
        } else if polices.pretes()
            && let Ok(r) = racine.single()
        {
            avancer(&mut commands, &mut ouv, r, (maintenant, passer_demande(&clavier, &souris)));
        }
        return;
    };
    let mut t = maintenant - debut;
    if passer_demande(&clavier, &souris) || erreur {
        t = passer(t);
        ouv.debut = Some(maintenant - t);
    }
    let Some(o) = opacite(t) else {
        fermer(&mut commands, &mut ouv);
        return;
    };
    for (Fondu(c), mut texte) in &mut fondus {
        texte.0 = c.with_alpha(c.alpha() * o);
    }
}

/// Le joueur passe un écran (ouverture, texte de l'introduction) : un clic, ou une touche
/// autre qu'une touche de modification. Alt, Ctrl, Maj et Super n'y comptent pas : le
/// système en rejoue la pression quand la fenêtre prend le focus (Alt gauche, 0,3 s après
/// l'ouverture), et Alt-Tab ne doit rien passer.
pub(crate) fn passer_demande(clavier: &ButtonInput<KeyCode>, souris: &ButtonInput<MouseButton>) -> bool {
    use KeyCode::*;
    let modification = |k: &&KeyCode| {
        matches!(
            k,
            AltLeft
                | AltRight
                | ControlLeft
                | ControlRight
                | ShiftLeft
                | ShiftRight
                | SuperLeft
                | SuperRight
                | Meta
                | Hyper
                | Fn
                | FnLock
                | CapsLock
                | NumLock
                | ScrollLock
        )
    };
    clavier.get_just_pressed().any(|k| !modification(&k)) || souris.get_just_pressed().next().is_some()
}

/// L'avis d'abord, tout de suite entier ; une fois lu ou passé, les organismes prennent sa place.
fn avancer(commands: &mut Commands, ouv: &mut OuvertureRes, racine: Entity, (maintenant, passe): (f32, bool)) {
    match ouv.avis {
        None => {
            poser_avis(commands, racine);
            ouv.avis = Some(maintenant);
        }
        Some(depuis) if passe || maintenant - depuis >= TENUE_AVIS => {
            commands.entity(racine).despawn_children();
            poser_ouverture(commands, racine);
            ouv.debut = Some(maintenant);
        }
        Some(_) => {}
    }
}

/// L'avis du lancement : version de travail, assets faits par IA.
fn poser_avis(commands: &mut Commands, racine: Entity) {
    use crate::charte::{DOUX, PAPIER, texte, titre};
    commands.entity(racine).with_children(|r| {
        r.spawn(titre(TITRE_AVIS, 56.0));
        for paragraphe in AVIS {
            let bloc = Node { max_width: px(900), ..default() };
            r.spawn((texte(paragraphe, 26.0, PAPIER), TextLayout::justify(bevy::text::Justify::Center), bloc));
        }
        r.spawn(texte("Une touche ou un clic pour continuer", 20.0, DOUX));
    });
}

/// Contenu de l'écran d'ouverture : une ligne d'en-tête, puis chaque source, ses
/// organismes et ses données ; tout transparent, le fondu l'éclaire.
fn poser_ouverture(commands: &mut Commands, racine: Entity) {
    use crate::charte::{DOUX, PAPIER, Style, texte};
    let invisible = |c: Color| c.with_alpha(0.0);
    commands.entity(racine).with_children(|r| {
        r.spawn((texte("Avec les données de", 24.0, invisible(DOUX)), Fondu(DOUX)));
        r.spawn(Node {
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Wrap,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::FlexStart,
            column_gap: px(56),
            row_gap: px(36),
            max_width: px(1100),
            ..default()
        })
        .with_children(|ligne| {
            for s in &SOURCES {
                ligne
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: px(10),
                        ..default()
                    })
                    .with_children(|source| {
                        source
                            .spawn(Node {
                                flex_direction: FlexDirection::Row,
                                align_items: AlignItems::Center,
                                column_gap: px(20),
                                ..default()
                            })
                            .with_children(|noms| {
                                for nom in s.organismes {
                                    noms.spawn((
                                        Text::new(nom.to_uppercase()),
                                        Style::Titre(36.0),
                                        TextColor(invisible(PAPIER)),
                                        Fondu(PAPIER),
                                    ));
                                }
                            });
                        source.spawn((texte(s.donnees, 20.0, invisible(DOUX)), Fondu(DOUX)));
                    });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'avis s'affiche entier dès la première image, reste, puis laisse la place aux organismes ; une touche le passe.
    #[test]
    fn l_avis_passe_avant_les_organismes() {
        let textes = |w: &mut World| w.query::<&Text>().iter(w).map(|t| t.0.clone()).collect::<Vec<_>>();
        let mut w = World::new();
        let racine = w.spawn((Ouverture, Node::default())).id();
        let mut ouv = OuvertureRes::default();
        let a = |w: &mut World, ouv: &mut OuvertureRes, quand: f32, passe: bool| {
            avancer(&mut w.commands(), ouv, racine, (quand, passe));
            w.flush();
        };
        a(&mut w, &mut ouv, 1.0, false);
        assert!(AVIS.iter().all(|p| textes(&mut w).iter().any(|t| t == p)), "{:?}", textes(&mut w));
        assert!(w.query::<&TextColor>().iter(&w).all(|c| c.0.alpha() == 1.0), "sans fondu");
        a(&mut w, &mut ouv, 1.0 + TENUE_AVIS - 0.1, false);
        assert!(ouv.debut.is_none());
        a(&mut w, &mut ouv, 1.0 + TENUE_AVIS, false);
        assert!(ouv.debut.is_some() && !textes(&mut w).iter().any(|t| AVIS.contains(&t.as_str())));
        assert!(textes(&mut w).iter().any(|t| t == "IGN"));
        let mut ouv = OuvertureRes { avis: Some(1.0), ..default() };
        a(&mut w, &mut ouv, 1.5, true);
        assert_eq!(ouv.debut, Some(1.5), "une touche le passe");
    }
}
