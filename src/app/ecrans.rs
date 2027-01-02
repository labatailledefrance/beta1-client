//! Écrans de chargement et d'introduction, avant de jouer.

#[allow(unused_imports)]
use super::*;
use crate::carte::tuiles::CarteRes;
use crate::chargement::{ChargementRes, Etape, Fermer, Signaler};
use crate::donnees::DonneesRes;
use crate::lancement::{Mode, ServeurRes};
use crate::ouverture::ecran::{OuvertureRes, passer_demande};
use crate::polices::Police;
use crate::state::StateRes;

/// Racine de l'écran de chargement, hors sa barre.
pub(super) type FiltreEcran = (With<Ecran>, Without<EcranBarre>);

/// Introduction (module `introduction`), après l'écran de chargement, qu'elle ferme.
#[derive(Resource, Default)]
pub(super) struct IntroductionRes {
    /// Début (recalé quand le joueur passe un texte) ; `None` tant que le chargement n'est pas fini.
    pub(super) debut: Option<f32>,
    /// Textes du catalogue, pris au début.
    pub(super) textes: Vec<String>,
    /// Voile noir posé sur l'écran de chargement.
    pub(super) voile: Option<Entity>,
    /// Texte affiché : son entité, et son rang.
    pub(super) texte: Option<(Entity, usize)>,
}

/// Voile du fondu au noir de l'introduction.
#[derive(Component)]
pub(super) struct Voile;

/// Texte de l'introduction.
#[derive(Component)]
pub(super) struct TexteIntroduction;

/// Consigne de l'introduction (Entrée pour la passer), en fondu avec le voile.
#[derive(Component)]
pub(super) struct AideIntroduction;

/// Écran de chargement : racine, lignes des étapes, barre d'avancement.
#[derive(Component)]
pub(super) struct Ecran;

#[derive(Component)]
pub(super) struct EcranLignes;

#[derive(Component)]
pub(super) struct EcranBarre;

/// Relève où en sont les étapes que personne d'autre ne signale (serveur, données nationales, globe, carte), et ce qui
/// empêche de finir.
pub(super) fn relever(
    state: Res<StateRes>,
    donnees: Res<DonneesRes>,
    globe: Res<GlobeRes>,
    carte_res: Res<CarteRes>,
    (police, fonts): (Option<Res<Police>>, Res<Assets<Font>>),
    c: Res<ChargementRes>,
    mut signaler: MessageWriter<Signaler>,
) {
    if c.0.ferme {
        return;
    }
    let d = &donnees.0;
    let mut noter = |e, faits, total| {
        signaler.write(Signaler::Etape(e, faits, total));
    };
    noter(Etape::Serveur, u32::from(state.0.camera.is_some()), 1);
    let faits = [
        d.publications.is_some(),
        d.departements.is_some(),
        d.constructions.is_some(),
        d.index.is_some(),
        police.is_some_and(|p| fonts.contains(&p.0)),
    ];
    noter(Etape::Donnees, faits.iter().filter(|f| **f).count() as u32, faits.len() as u32);
    // Manifeste des tiles lu : on sait ce que la publication contient.
    if d.departements.is_some() {
        match d.empreinte_monde {
            Some(_) => noter(Etape::Globe, u32::from(!globe.morceaux.is_empty()), 1),
            None => noter(Etape::Globe, 0, 0),
        }
        if !d.carte {
            noter(Etape::CarteNationale, 0, 0);
            noter(Etape::CarteDepart, 0, 0);
        }
    }
    if let Some((demandes, recus)) = carte_res.nationaux {
        noter(Etape::CarteNationale, recus, demandes);
    }
    if let Some((f, t)) = carte_res.depart {
        noter(Etape::CarteDepart, f, t);
    }
    let obstacle = d.erreur.clone().or_else(|| {
        matches!(state.0.status, ConnectionStatus::Rejected(_) | ConnectionStatus::Closed(_))
            .then(|| state.0.status_line())
    });
    signaler.write(Signaler::Obstacle(obstacle));
}

/// Écran de chargement : affiche l'avancement ; une fois tout prêt, passe la main à
/// l'introduction, qui le fermera ; une erreur y reste affichée.
#[allow(clippy::too_many_arguments)]
pub(super) fn chargement(
    state: Res<StateRes>,
    (police, fonts): (Option<Res<Police>>, Res<Assets<Font>>),
    c: Res<ChargementRes>,
    (ouv, mut intro, temps, mode): (Res<OuvertureRes>, ResMut<IntroductionRes>, Res<Time>, Res<Mode>),
    mut lignes: Query<&mut Text, With<EcranLignes>>,
    (mut barre, mut ecran): (Query<&mut Node, With<EcranBarre>>, Query<&mut Node, FiltreEcran>),
    mut gizmos: ResMut<GizmoConfigStore>,
    serveur: Res<ServeurRes>,
) {
    if c.0.ferme {
        return;
    }
    // Au menu, l'écran de chargement attend le choix d'un serveur (C-04, 2026-12-12).
    let voulu = if serveur.au_menu() { Display::None } else { Display::Flex };
    for mut n in &mut ecran {
        if n.display != voulu {
            n.display = voulu;
        }
    }
    // Les traits sont dessinés par la seconde caméra, après l'interface : cachés derrière l'écran.
    let traits = &mut gizmos.config_mut::<DefaultGizmoConfigGroup>().0.enabled;
    *traits = false;

    let ch = &c.0;
    let police_prete = police.is_some_and(|p| fonts.contains(&p.0));
    let mut texte = ch.lignes().join("\n");
    if let Some(e) = &ch.erreur {
        texte.push_str(&format!("\n\n{e}"));
    }
    // Police de repli de Bevy (ASCII seul) tant que celle de la publication n'est pas là.
    if !police_prete {
        texte = crate::chargement::ascii(&texte);
    }
    for mut t in &mut lignes {
        if t.0 != texte {
            t.0.clone_from(&texte);
        }
    }
    for mut n in &mut barre {
        let voulue = percent(100.0 * ch.part());
        if n.width != voulue {
            n.width = voulue;
        }
    }
    // Tout chargé, après l'écran d'ouverture : l'introduction prend la suite et fermera
    // l'écran (le jeu ne s'ouvre ni sous l'un ni sous l'autre).
    if ouv.fini && serveur.partie && ch.fini() && intro.debut.is_none() {
        info!("chargement terminé");
        intro.debut = Some(temps.elapsed_secs());
        let sans = std::env::var("LBDF_INTRO").is_ok_and(|v| v == "0")
            || *mode == Mode::Editeur
            || matches!(serveur.lancement, Lancement::Reprise(_));
        let textes = state.0.catalogue.as_ref().map(crate::textes::Textes::new);
        // Les textes du scénario du serveur, sinon ceux du mod (G-06).
        intro.textes = match textes {
            Some(t) if !sans => crate::lancement::textes_introduction(serveur.scenario(), |k| t.get(k)),
            _ => Vec::new(),
        };
    }
}

/// Introduction : fondu au noir de l'écran de chargement, textes du scénario en fondu ;
/// le dernier mène au jeu sans fondu. Une touche ou un clic passe au texte suivant, Entrée
/// ou Échap au jeu (la consigne est en bas à droite). À la fin, l'écran de chargement est
/// fermé, une fois pour toutes.
#[allow(clippy::too_many_arguments)]
pub(super) fn introduction(
    mut commands: Commands,
    mut intro: ResMut<IntroductionRes>,
    c: Res<ChargementRes>,
    mut fermer: MessageWriter<Fermer>,
    temps: Res<Time>,
    (clavier, souris): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    ecran: Query<Entity, With<Ecran>>,
    mut voiles: Query<&mut BackgroundColor, With<Voile>>,
    mut textes: Query<(&mut Text, &mut TextColor), With<TexteIntroduction>>,
    mut aides: Query<&mut TextColor, (With<AideIntroduction>, Without<TexteIntroduction>)>,
    mut gizmos: ResMut<GizmoConfigStore>,
) {
    use crate::charte::{DOUX, ENCRE, PAPIER, Style, texte as libelle};
    use crate::introduction::{Moment, duree, moment, passer};
    let Some(debut) = intro.debut else { return };
    if c.0.ferme {
        return;
    }
    let longueurs: Vec<usize> = intro.textes.iter().map(|t| t.chars().count()).collect();
    let maintenant = temps.elapsed_secs();
    let mut t = maintenant - debut;
    if clavier.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Escape]) {
        t = duree(&longueurs);
    } else if passer_demande(&clavier, &souris) {
        t = passer(t, &longueurs);
    }
    intro.debut = Some(maintenant - t);
    let Ok(racine) = ecran.single() else { return };
    let (voile, texte) = match moment(t, &longueurs) {
        Moment::Fin => {
            fermer.write(Fermer);
            gizmos.config_mut::<DefaultGizmoConfigGroup>().0.enabled = true;
            commands.entity(racine).despawn();
            return;
        }
        Moment::Noir(o) => (o, None),
        Moment::Texte(k, o) => (1.0, Some((k, o))),
    };
    let noir = ENCRE.with_alpha(voile);
    let aide = DOUX.with_alpha(voile);
    for mut c in &mut aides {
        c.0 = aide;
    }
    match intro.voile.and_then(|e| voiles.get_mut(e).ok()) {
        Some(mut b) => b.0 = noir,
        None if intro.voile.is_none() => {
            let e = commands
                .spawn((
                    Voile,
                    ZIndex(10),
                    BackgroundColor(noir),
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100),
                        height: percent(100),
                        ..default()
                    },
                    ChildOf(racine),
                    children![(
                        AideIntroduction,
                        libelle("Entrée : passer l'introduction", 22.0, aide),
                        Node { position_type: PositionType::Absolute, right: px(24), bottom: px(20), ..default() },
                    )],
                ))
                .id();
            intro.voile = Some(e);
        }
        None => {}
    }
    let Some((k, o)) = texte else { return };
    let couleur = PAPIER.with_alpha(o);
    match intro.texte {
        Some((e, rang)) => {
            if let Ok((mut x, mut c)) = textes.get_mut(e) {
                if rang != k {
                    x.0.clone_from(&intro.textes[k]);
                    intro.texte = Some((e, k));
                }
                c.0 = couleur;
            }
        }
        None => {
            // Centré à l'écran, au-dessus du voile, sur 900 pixels de large au plus.
            let mut e = None;
            commands
                .spawn((
                    ZIndex(20),
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100),
                        height: percent(100),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    ChildOf(racine),
                ))
                .with_children(|cadre| {
                    e = Some(
                        cadre
                            .spawn((
                                TexteIntroduction,
                                Text::new(intro.textes[k].clone()),
                                Style::Texte(36.0),
                                TextColor(couleur),
                                TextLayout::justify(bevy::text::Justify::Center),
                                Node { max_width: px(900), ..default() },
                            ))
                            .id(),
                    );
                });
            intro.texte = e.map(|e| (e, k));
        }
    }
}
