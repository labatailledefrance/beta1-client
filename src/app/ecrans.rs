//! Écrans d'ouverture, de chargement et d'introduction, avant de jouer.

#[allow(unused_imports)]
use super::*;

/// Racine de l'écran de chargement, hors sa barre.
pub(super) type FiltreEcran = (With<Ecran>, Without<EcranBarre>);

/// Écran d'ouverture (module `ouverture`) : polices reçues, fondu.
#[derive(Resource, Default)]
pub(crate) struct OuvertureRes {
    /// Publication lue, rendue au reste du client (`DonneesRes`) une fois les polices reçues :
    /// tout le reste du chargement l'attend.
    pub(super) attente: Option<Publications>,
    /// Réponses des polices reçues, chargées ou non (trois en tout).
    pub(super) polices: u8,
    /// Poignées des polices, réservées à la demande, remplies à la réception.
    pub(super) poignees: Option<[Handle<Font>; POLICES as usize]>,
    /// Instant où l'avis s'est affiché, avant les organismes.
    pub(super) avis: Option<f32>,
    /// Instant de l'ouverture des organismes, recalé quand le joueur passe l'écran.
    pub(super) debut: Option<f32>,
    /// Écran fermé, une fois pour toutes : l'écran de chargement prend la suite.
    pub(crate) fini: bool,
}

/// Polices de l'interface demandées.
pub(super) const POLICES: u8 = 4;

impl OuvertureRes {
    /// Polices reçues (chargées ou non) : l'écran peut s'ouvrir.
    fn pret(&self) -> bool {
        self.polices >= POLICES
    }
}

/// Écran d'ouverture : racine opaque, posée dès la première image.
#[derive(Component)]
pub(super) struct Ouverture;

/// Texte de l'écran d'ouverture, et sa couleur pleine : son opacité suit le fondu.
#[derive(Component)]
pub(super) struct Fondu(pub(super) Color);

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

/// Ce que les autres modules signalent des données qu'ils chargent : l'app seule écrit l'écran
/// de chargement et l'état des données.
#[derive(Message, Debug, Clone, PartialEq)]
pub(crate) enum Signaler {
    /// Avancement d'une étape de l'écran de chargement : (faits, total) ; total nul : rien à charger.
    Etape(Etape, u32, u32),
    /// Un fichier indispensable manque ou est refusé : montré au joueur.
    Erreur(String),
}

/// Note ce que les modules ont signalé, dans l'ordre ; avant l'écran de chargement, pour qu'il
/// ne se ferme pas sur l'avancement d'une image passée.
pub(crate) fn noter_chargement(
    mut lus: MessageReader<Signaler>,
    mut c: ResMut<ChargementRes>,
    mut donnees: ResMut<DonneesRes>,
) {
    for s in lus.read() {
        match s {
            Signaler::Etape(e, faits, total) => c.0.noter(*e, *faits, *total),
            Signaler::Erreur(e) => donnees.0.erreur = Some(e.clone()),
        }
    }
}

/// Écran de chargement : note les étapes de ce module, affiche l'avancement ; une
/// fois tout prêt, passe la main à l'introduction, qui le fermera ; une erreur y reste affichée.
#[allow(clippy::too_many_arguments)]
pub(super) fn chargement(
    state: Res<StateRes>,
    donnees: Res<DonneesRes>,
    globe: Res<GlobeRes>,
    carte_res: Res<CarteRes>,
    police: Option<Res<Police>>,
    fonts: Res<Assets<Font>>,
    mut c: ResMut<ChargementRes>,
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

    let (d, ch) = (&donnees.0, &mut c.0);
    ch.noter(Etape::Serveur, u32::from(state.0.camera.is_some()), 1);
    let police_prete = police.is_some_and(|p| fonts.contains(&p.0));
    let faits = [
        d.publications.is_some(),
        d.departements.is_some(),
        d.constructions.is_some(),
        d.index.is_some(),
        police_prete,
    ];
    ch.noter(Etape::Donnees, faits.iter().filter(|f| **f).count() as u32, faits.len() as u32);
    // Manifeste des tiles lu : on sait ce que la publication contient.
    if d.departements.is_some() {
        match d.empreinte_monde {
            Some(_) => ch.noter(Etape::Globe, u32::from(!globe.morceaux.is_empty()), 1),
            None => ch.noter(Etape::Globe, 0, 0),
        }
        if !d.carte {
            ch.noter(Etape::CarteNationale, 0, 0);
            ch.noter(Etape::CarteDepart, 0, 0);
        }
    }
    if let Some((demandes, recus)) = carte_res.nationaux {
        ch.noter(Etape::CarteNationale, recus, demandes);
    }
    if let Some((f, t)) = carte_res.depart {
        ch.noter(Etape::CarteDepart, f, t);
    }
    ch.erreur = d.erreur.clone().or_else(|| {
        matches!(state.0.status, ConnectionStatus::Rejected(_) | ConnectionStatus::Closed(_))
            .then(|| state.0.status_line())
    });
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
    mut c: ResMut<ChargementRes>,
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
            c.0.fermer();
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

/// Écran d'ouverture : s'ouvre une fois les polices là (rien ne s'affiche
/// avant dans une autre police), fond, se passe d'une touche ou d'un clic ; une erreur
/// (données, connexion) l'abrège, pour que l'écran de chargement la montre.
#[allow(clippy::too_many_arguments)]
pub(super) fn ouverture(
    mut commands: Commands,
    mut ouv: ResMut<OuvertureRes>,
    donnees: Res<DonneesRes>,
    state: Res<StateRes>,
    temps: Res<Time>,
    clavier: Res<ButtonInput<KeyCode>>,
    souris: Res<ButtonInput<MouseButton>>,
    racine: Query<Entity, With<Ouverture>>,
    mut fondus: Query<(&Fondu, &mut TextColor)>,
    (mode, serveur): (Res<Mode>, Res<ServeurRes>),
) {
    use crate::ouverture::{ATTENTE_MAX, opacite, passer};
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
        if erreur || (ouv.avis.is_none() && maintenant > ATTENTE_MAX) || (sans && ouv.pret()) {
            fermer(&mut commands, &mut ouv);
        } else if ouv.pret()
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
pub(super) fn passer_demande(clavier: &ButtonInput<KeyCode>, souris: &ButtonInput<MouseButton>) -> bool {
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
        Some(depuis) if passe || maintenant - depuis >= crate::ouverture::TENUE_AVIS => {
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
    use crate::ouverture::{AVIS, TITRE_AVIS};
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
pub(super) fn poser_ouverture(commands: &mut Commands, racine: Entity) {
    use crate::charte::{DOUX, PAPIER, Style, texte};
    use crate::ouverture::SOURCES;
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
    use bevy::ecs::system::RunSystemOnce;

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
        assert!(crate::ouverture::AVIS.iter().all(|p| textes(&mut w).iter().any(|t| t == p)), "{:?}", textes(&mut w));
        assert!(w.query::<&TextColor>().iter(&w).all(|c| c.0.alpha() == 1.0), "sans fondu");
        a(&mut w, &mut ouv, 1.0 + crate::ouverture::TENUE_AVIS - 0.1, false);
        assert!(ouv.debut.is_none());
        a(&mut w, &mut ouv, 1.0 + crate::ouverture::TENUE_AVIS, false);
        assert!(ouv.debut.is_some() && !textes(&mut w).iter().any(|t| crate::ouverture::AVIS.contains(&t.as_str())));
        assert!(textes(&mut w).iter().any(|t| t == "IGN"));
        let mut ouv = OuvertureRes { avis: Some(1.0), ..default() };
        a(&mut w, &mut ouv, 1.5, true);
        assert_eq!(ouv.debut, Some(1.5), "une touche le passe");
    }

    #[test]
    fn chargement_signale_par_les_modules() {
        let mut w = World::new();
        w.init_resource::<Messages<Signaler>>();
        w.init_resource::<ChargementRes>();
        w.init_resource::<DonneesRes>();
        w.write_message(Signaler::Etape(Etape::Lieux, 0, 1));
        w.write_message(Signaler::Etape(Etape::Lieux, 1, 1));
        w.write_message(Signaler::Etape(Etape::ReliefDepart, 3, 9));
        w.write_message(Signaler::Erreur("lieux.bin illisible".into()));
        w.run_system_once(noter_chargement).unwrap();
        let c = &w.resource::<ChargementRes>().0;
        assert!(c.finie(Etape::Lieux) && !c.finie(Etape::ReliefDepart));
        assert_eq!(w.resource::<DonneesRes>().0.erreur.as_deref(), Some("lieux.bin illisible"));
    }
}
