//! Menu principal (F-04, 2026-12-12) : au lancement, après l'écran des sources de données,
//! sur la vue de la batterie de la pointe d'Ouessant. Jouer (la partie officielle, son état
//! sous le bouton), Serveur personnalisé (la liste, à la manière de Minecraft), Éditeur de
//! scénario (le serveur du contenu choisi dans la même liste, précédée du serveur officiel),
//! Options, Crédits, Quitter. Aucune partie n'est ouverte avant le choix d'un serveur ;
//! changer de serveur de données, ou ouvrir l'éditeur, relance le client ([`crate::lancement`]).
//!
//! Un pseudo se choisit en rejoignant une partie, celui de la dernière fois proposé (H-02) : Entrée suffit.
//!
//! L'interface du jeu est cachée tant que le menu est là ; les panneaux marqués [`AuMenu`]
//! (ouverture, chargement, options, ce menu) restent.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::protocol::MAX_PSEUDO;

use super::options;
use crate::app::{OuvertureRes, ServeurRes, au_menu};
use crate::chargement::Etape;
use crate::charte::*;
use crate::discussion::Pseudo;
use crate::lancement::{Etat, OFFICIEL, Relance};
use crate::options::reglages::ReglerTouche;
use crate::serveurs::{self, NOM_PAR_DEFAUT, Serveur};

/// Reste visible au menu : les autres racines de l'interface y sont cachées.
#[derive(Component)]
pub struct AuMenu;

/// Rangées de la liste des serveurs visibles à la fois.
const RANGEES: usize = 5;
/// Deux clics sur une rangée en moins de cela (s) : rejoindre.
const DOUBLE_CLIC: f32 = 0.4;

/// Écran du menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Ecran {
    #[default]
    Accueil,
    Serveurs,
}

/// Boutons de l'accueil, dans l'ordre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accueil {
    Jouer,
    Serveurs,
    Editeur,
    Options,
    Credits,
    Quitter,
}

const ACCUEIL: [(Accueil, &str); 6] = [
    (Accueil::Jouer, "Jouer"),
    (Accueil::Serveurs, "Serveur personnalisé"),
    (Accueil::Editeur, "Éditeur de scénario"),
    (Accueil::Options, "Options"),
    (Accueil::Credits, "Crédits"),
    (Accueil::Quitter, "Quitter"),
];

/// Ce que fait le serveur choisi dans la liste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum But {
    /// Le rejoindre (Serveur personnalisé) ; la liste se gère ici.
    #[default]
    Jouer,
    /// Éditer un scénario sur son contenu (Éditeur de scénario) ; le serveur officiel en tête.
    Editer,
}

/// État d'un serveur de la liste.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Sonde {
    Attente,
    Pret(Etat, u32),
    Erreur(String),
}

/// Champ de la saisie.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Champ {
    Nom,
    Adresse,
}

/// Ce que la saisie fait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeSaisie {
    Ajouter,
    Modifier(usize),
    /// Connexion directe : rejoindre sans garder l'adresse.
    Direct,
}

/// Fenêtre de saisie d'un serveur.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Saisie {
    mode: ModeSaisie,
    nom: String,
    adresse: String,
    champ: Champ,
    erreur: Option<String>,
}

/// Fenêtre du pseudo, avant de rejoindre un serveur.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ChoixPseudo {
    texte: String,
    /// Encore celui qu'on propose : la première lettre tapée le remplace.
    propose: bool,
    /// Serveur à rejoindre ensuite.
    adresse: String,
}

impl ChoixPseudo {
    /// Le texte, à compléter ; ce qui était proposé s'efface d'abord.
    fn ouvrir(&mut self) -> &mut String {
        if std::mem::take(&mut self.propose) {
            self.texte.clear();
        }
        &mut self.texte
    }

    /// Ajoute ce qu'on tape, jusqu'à [`MAX_PSEUDO`] caractères.
    fn taper(&mut self, c: &str) {
        let t = self.ouvrir();
        let place = MAX_PSEUDO.saturating_sub(t.chars().count());
        t.extend(c.chars().filter(|x| !x.is_control()).take(place));
    }
}

/// État du menu.
#[derive(Resource, Default)]
struct MenuPrincipal {
    ecran: Ecran,
    /// Ce que fait le serveur choisi dans la liste.
    but: But,
    /// Bouton de l'accueil sous le clavier.
    choix: usize,
    liste: Vec<Serveur>,
    /// Rangée choisie dans la liste.
    choisi: Option<usize>,
    /// Première rangée visible.
    defile: usize,
    etats: BTreeMap<String, Sonde>,
    saisie: Option<Saisie>,
    pseudo: Option<ChoixPseudo>,
    /// Confirmation de la suppression de la rangée choisie.
    supprimer: bool,
    /// Message (retour d'une partie, refus).
    message: Option<String>,
    /// Dernier clic sur une rangée : (rangée, instant).
    dernier_clic: Option<(usize, f32)>,
}

impl MenuPrincipal {
    /// Rangées de la liste : les serveurs gardés ; pour l'éditeur, précédés du serveur de ce
    /// processus (`officiel`, le serveur officiel hors essais).
    fn rangees(&self, officiel: &str) -> Vec<Serveur> {
        match self.but {
            But::Jouer => self.liste.clone(),
            But::Editer => {
                let nom = if officiel == OFFICIEL { "Serveur officiel" } else { officiel };
                let premier = Serveur { nom: nom.to_owned(), adresse: officiel.to_owned() };
                std::iter::once(premier).chain(self.liste.iter().filter(|x| x.adresse != officiel).cloned()).collect()
            }
        }
    }

    /// Serveur de la rangée choisie.
    fn serveur_choisi(&self, officiel: &str) -> Option<Serveur> {
        self.choisi.and_then(|k| self.rangees(officiel).get(k).cloned())
    }

    /// Ouvre la liste des serveurs pour ce but.
    fn ouvrir_liste(&mut self, but: But, s: &Sondes, serveur: &ServeurRes) {
        self.ecran = Ecran::Serveurs;
        self.message = None;
        if self.but != but {
            self.but = but;
            self.choisi = None;
            self.defile = 0;
        }
        rafraichir(self, s, serveur);
    }
}

/// Réponses des sondes de la liste : (adresse, état).
type ReponseSonde = (String, Result<(Etat, u32), String>);

#[derive(Resource)]
struct Sondes {
    sortie: Sender<ReponseSonde>,
    recus: Mutex<Receiver<ReponseSonde>>,
}

/// Ce qu'on clique dans le menu.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Clic {
    Accueil(usize),
    Rangee(usize),
    Rejoindre,
    Direct,
    Ajouter,
    Modifier,
    Supprimer,
    Rafraichir,
    /// Depuis la liste de l'éditeur : la liste des serveurs personnalisés, pour la gérer.
    Gerer,
    Retour,
    Champ(Champ),
    SaisieOk,
    SaisieAnnuler,
    PseudoOk,
    PseudoAnnuler,
    SupprimerOk,
    SupprimerAnnuler,
}

#[derive(Component)]
struct RacineMenuPrincipal;

/// Plugin du menu principal (au jeu, lancé sur le menu).
pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        let (sortie, recus) = channel();
        let message = match &app.world().resource::<ServeurRes>().lancement {
            crate::lancement::Lancement::Menu { message, .. } => message.clone(),
            crate::lancement::Lancement::Direct => None,
        };
        app.insert_resource(MenuPrincipal { liste: serveurs::charger(), message, ..default() })
            .init_resource::<Scene>()
            .insert_resource(Sondes { sortie, recus: Mutex::new(recus) })
            .add_systems(Startup, (poser, essai))
            .add_systems(
                Update,
                (
                    sondes,
                    heure_du_fond,
                    lever_le_voile.run_if(au_menu),
                    (catalogue_du_fond, jouer_la_scene).chain().run_if(au_menu),
                    jouer_essai.run_if(au_menu),
                    (clavier, cliquer).chain().run_if(au_menu).run_if(options::menu_ferme),
                ),
            )
            .add_systems(PostUpdate, (masquer_le_jeu, dessiner).chain().before(crate::app::apply_font));
    }
}

/// Essai (`LBDF_MENU=serveurs`, `LBDF_MENU=editeur`) : le menu ouvert sur la liste des
/// serveurs, pour les rejoindre ou pour l'éditeur.
fn essai(mut menu: ResMut<MenuPrincipal>, s: Res<Sondes>, serveur: Res<ServeurRes>) {
    match std::env::var("LBDF_MENU").as_deref() {
        Ok("serveurs") => menu.ouvrir_liste(But::Jouer, &s, &serveur),
        Ok("editeur") => menu.ouvrir_liste(But::Editer, &s, &serveur),
        _ => {}
    }
}

/// Essai (`LBDF_MENU=jouer`) : Jouer dès le menu affiché.
fn jouer_essai(ouv: Res<OuvertureRes>, mut commands: Commands, mut fait: Local<bool>) {
    if !*fait && ouv.fini && std::env::var("LBDF_MENU").is_ok_and(|v| v == "jouer") {
        *fait = true;
        commands.queue(crate::app::ouvrir_partie);
    }
}

/// Racine du menu, cachée jusqu'à la fin de l'écran des sources.
fn poser(mut commands: Commands) {
    commands.spawn((
        RacineMenuPrincipal,
        AuMenu,
        super::Bloque,
        RelativeCursorPosition::default(),
        GlobalZIndex(1050),
        BackgroundColor(ENCRE),
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            display: Display::None,
            ..default()
        },
    ));
}

/// Ce qui reste du voile une fois levé : la scène se voit, les textes se lisent.
const VOILE: f32 = 0.35;
/// Temps que met le voile à se lever (s).
const LEVEE: f32 = 1.5;

/// Un voile opaque cache la scène tant que son relief ou ses matières manquent (au premier lancement, des dizaines de
/// secondes) ; il se lève ensuite, une fois pour toutes.
fn lever_le_voile(
    chargement: Res<crate::app::ChargementRes>,
    temps: Res<Time>,
    mut leve: Local<f32>,
    mut racine: Query<&mut BackgroundColor, With<RacineMenuPrincipal>>,
) {
    let prete = [Etape::ReliefDepart, Etape::Matieres].iter().all(|e| chargement.0.finie(*e));
    if *leve >= 1.0 || !prete {
        return;
    }
    *leve = (*leve + temps.delta_secs() / LEVEE).min(1.0);
    for mut fond in &mut racine {
        fond.0 = ENCRE.with_alpha(1.0 - (1.0 - VOILE) * *leve);
    }
}

/// Racines de l'interface du jeu : celles qui ne restent pas au menu.
type RacinesDuJeu = (With<Node>, Without<ChildOf>, Without<AuMenu>);

/// Cache l'interface du jeu tant que le menu est là, et la rend à l'ouverture de la partie.
fn masquer_le_jeu(
    serveur: Res<ServeurRes>,
    mut racines: Query<(Entity, &mut Visibility), RacinesDuJeu>,
    mut cachees: Local<Vec<Entity>>,
) {
    if serveur.au_menu() {
        for (e, mut v) in &mut racines {
            if *v != Visibility::Hidden {
                *v = Visibility::Hidden;
                cachees.push(e);
            }
        }
    } else if !cachees.is_empty() {
        for e in cachees.drain(..) {
            if let Ok((_, mut v)) = racines.get_mut(e) {
                *v = Visibility::Inherited;
            }
        }
    }
}

/// Heure UTC de la scène du fond (h) : 15 h à Paris en hiver.
const HEURE_DU_FOND: i64 = 14;

/// Au menu, sans serveur rejoint, le client n'a pas l'heure du monde : la scène du fond est
/// à une heure fixe du jour (ciel, lumière), comme une scène fixe.
fn heure_du_fond(
    serveur: Res<ServeurRes>,
    state: Res<crate::app::StateRes>,
    mut etat: MessageWriter<crate::app::ModifierEtat>,
) {
    if !serveur.au_menu() || state.0.horloge.is_some() {
        return;
    }
    let maintenant =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let jour = maintenant - maintenant.rem_euclid(86_400_000);
    etat.write(crate::app::ModifierEtat::Horloge(0, jour + HEURE_DU_FOND * 3_600_000));
}

/// Taille au plus de la réponse de `GET /catalogue` (octets).
const MAX_CATALOGUE: u64 = 16 << 20;

/// Réponse de `GET /catalogue` : ses octets, ou l'erreur.
type ReponseCatalogue = Result<Vec<u8>, String>;

/// Scène du fond (module [`crate::fond`]) : catalogue demandé, puis reçu ; temps de la scène.
#[derive(Resource, Default)]
pub(crate) struct Scene {
    reponse: Option<Mutex<Receiver<ReponseCatalogue>>>,
    /// Catalogue et affichage reçus : la scène se joue.
    prete: bool,
    /// Pièces de la batterie, telles qu'un serveur les enverrait.
    pieces: Vec<beta1_common::protocol::UniteVue>,
    /// Temps de la scène au dernier pas (s).
    t: f32,
    feu: bool,
}

/// Demande le catalogue et l'affichage du serveur du menu (`GET /catalogue`), sans
/// rejoindre la partie, puis les donne à l'état du client : la scène du fond a ses types
/// et ses modèles. Sans eux (serveur ancien, injoignable), le fond reste le relief seul.
fn catalogue_du_fond(mut scene: ResMut<Scene>, mut etat: MessageWriter<crate::app::ModifierEtat>) {
    if scene.prete {
        return;
    }
    let Some(rx) = &scene.reponse else {
        let Some(url) = crate::lancement::url_etat(&crate::reseau::server_url()) else { return };
        let url = url.replacen("/etat", "/catalogue", 1);
        let (sortie, rx) = channel();
        crate::reseau::obtenir(url, MAX_CATALOGUE, sortie);
        scene.reponse = Some(Mutex::new(rx));
        return;
    };
    let Some(r) = rx.lock().ok().and_then(|rx| rx.try_recv().ok()) else { return };
    let lus = r.ok().and_then(|o| {
        let (c, a) = crate::fond::lire_catalogue(&o)?;
        Some((beta1_common::catalogue::Catalogue::decode(c).ok()?, beta1_common::affichage::Affichage::decode(a).ok()?))
    });
    let Some((catalogue, affichage)) = lus else {
        warn!("fond du menu : catalogue illisible ou absent, relief seul");
        scene.reponse = None;
        scene.prete = true;
        return;
    };
    scene.pieces = crate::fond::pieces(&catalogue);
    info!("fond du menu : {} pièces", scene.pieces.len());
    // Les messages de la scène passent par la réception, comme ceux d'une partie.
    etat.write(crate::app::ModifierEtat::Scene(Box::new((catalogue, affichage))));
    scene.prete = true;
}

/// Joue la scène : le temps avance au rythme du jeu (20 ticks par seconde), les pièces
/// tirent par salves, le feu brûle.
fn jouer_la_scene(
    temps: Res<Time>,
    mut scene: ResMut<Scene>,
    state: Res<crate::app::StateRes>,
    mut etat: MessageWriter<crate::app::ModifierEtat>,
) {
    if !scene.prete || scene.pieces.is_empty() {
        return;
    }
    let t = temps.elapsed_secs();
    let t0 = std::mem::replace(&mut scene.t, t);
    let tick = 1 + (t * beta1_common::protocol::TICKS_PER_SECOND as f32) as u64;
    let tirs = match &state.0.catalogue {
        Some(c) => {
            let ecart = if crate::accessibilite::epilepsie() { crate::fond::ECART_DOUX } else { crate::fond::ECART };
            crate::fond::coups(t0, t, ecart).into_iter().filter_map(|k| crate::fond::tir(c, k)).collect()
        }
        None => Vec::new(),
    };
    let mut messages = vec![crate::fond::unites(tick, &scene.pieces, tirs).encode()];
    if !scene.feu {
        messages.push(crate::fond::feu(tick, false).encode());
        scene.feu = true;
    }
    etat.write(crate::app::ModifierEtat::Recevoir(tick, messages));
}

/// En quittant le menu : le feu de la scène s'éteint, puis l'état du client repart de
/// zéro pour la partie (sa poignée de main n'est acceptée qu'en connexion).
pub(crate) fn effacer_la_scene(world: &mut World) {
    let joue = world.get_resource::<Scene>().is_some_and(|s| s.prete && !s.pieces.is_empty());
    let mut state = world.resource_mut::<crate::app::StateRes>();
    let s = &mut state.0;
    if joue {
        let tick = s.tick.unwrap_or(1) + 1;
        s.receive(&crate::fond::feu(tick, true).encode());
    }
    // Versions croissantes : les couches qui les suivent se refont.
    *s = crate::state::ClientState {
        version_feux: s.version_feux + 1,
        version_corps: s.version_corps + 1,
        version_constructions: s.version_constructions + 1,
        version_comptes: s.version_comptes + 1,
        version_densites: s.version_densites + 1,
        version_communes: s.version_communes + 1,
        ..Default::default()
    };
}

/// Réponses des sondes de la liste.
fn sondes(s: Res<Sondes>, mut menu: ResMut<MenuPrincipal>) {
    let Ok(r) = s.recus.lock() else { return };
    for (adresse, e) in r.try_iter() {
        let sonde = match e {
            Ok((e, ms)) => Sonde::Pret(e, ms),
            Err(e) => Sonde::Erreur(e),
        };
        menu.etats.insert(adresse, sonde);
    }
}

/// Interroge tous les serveurs de la liste (à l'ouverture de la liste et sur Rafraîchir) ;
/// celui de ce processus à l'adresse de ses données (`http://` des essais compris).
fn rafraichir(menu: &mut MenuPrincipal, s: &Sondes, serveur: &ServeurRes) {
    menu.etats.clear();
    for x in menu.rangees(&serveur.adresse) {
        let url = if x.adresse == serveur.adresse {
            crate::lancement::url_etat(&crate::reseau::server_url())
        } else {
            Some(format!("https://{}/etat", x.adresse))
        };
        let Some(url) = url else { continue };
        menu.etats.insert(x.adresse.clone(), Sonde::Attente);
        crate::reseau::sonder(x.adresse, url, s.sortie.clone());
    }
}

/// Demande son pseudo au joueur qui veut rejoindre un serveur ([`partir`] ensuite) ; pour l'éditeur, relance le client en
/// éditeur sur le contenu de ce serveur. Un serveur d'une autre version est refusé ici.
fn rejoindre(
    adresse: &str,
    etat: Option<&Sonde>,
    serveur: &ServeurRes,
    menu: &mut MenuPrincipal,
    sortie: &mut MessageWriter<AppExit>,
) {
    if let Some(Sonde::Pret(e, _)) = etat
        && !e.compatible()
    {
        menu.message =
            Some(format!("Version différente : « {adresse} » attend un autre client (serveur {}).", e.serveur));
        return;
    }
    if menu.but == But::Editer {
        info!("éditeur sur le contenu de {adresse} : relance du client");
        let r = Relance::vers_editeur((adresse != serveur.adresse).then_some(adresse));
        crate::app::relancer(&r, sortie);
    } else {
        let texte = Pseudo::charger().0;
        menu.pseudo = Some(ChoixPseudo { texte, propose: true, adresse: adresse.to_owned() });
    }
}

/// Le pseudo choisi, rejoint le serveur : celui de ce processus (ses données sont déjà là) sans relance, un autre en
/// relançant le client, qui relira le pseudo dans les préférences.
fn partir(
    menu: &mut MenuPrincipal,
    serveur: &ServeurRes,
    commands: &mut Commands,
    sortie: &mut MessageWriter<AppExit>,
) {
    let Some(ChoixPseudo { texte, adresse, .. }) = menu.pseudo.take() else { return };
    let pseudo = Pseudo::saisi(&texte);
    pseudo.garder();
    commands.insert_resource(pseudo);
    if adresse == serveur.adresse {
        commands.queue(crate::app::ouvrir_partie);
    } else {
        info!("serveur {adresse} : relance du client");
        crate::app::relancer(&Relance::vers_serveur(&adresse), sortie);
    }
}

/// Garde la liste dans les préférences.
fn garder(menu: &MenuPrincipal) {
    if let Err(e) = serveurs::garder(&menu.liste) {
        warn!("serveurs : {e}");
    }
}

/// Valide la saisie : ajoute, modifie ou rejoint.
fn valider(menu: &mut MenuPrincipal, s: &Sondes, serveur: &ServeurRes, sortie: &mut MessageWriter<AppExit>) {
    let Some(saisie) = menu.saisie.clone() else { return };
    let x = match Serveur::saisi(&saisie.nom, &saisie.adresse) {
        Ok(x) => x,
        Err(e) => {
            if let Some(m) = menu.saisie.as_mut() {
                m.erreur = Some(e.to_owned());
            }
            return;
        }
    };
    menu.saisie = None;
    match saisie.mode {
        ModeSaisie::Direct => {
            let etat = menu.etats.get(&x.adresse).cloned();
            rejoindre(&x.adresse, etat.as_ref(), serveur, menu, sortie);
            return;
        }
        ModeSaisie::Ajouter if menu.liste.len() < serveurs::MAX_SERVEURS => {
            menu.liste.push(x.clone());
            menu.choisi = Some(menu.liste.len() - 1);
        }
        ModeSaisie::Ajouter => {
            menu.message = Some(format!("Liste pleine : {} serveurs au plus.", serveurs::MAX_SERVEURS));
            return;
        }
        ModeSaisie::Modifier(k) => {
            if let Some(v) = menu.liste.get_mut(k) {
                *v = x.clone();
            }
        }
    }
    garder(menu);
    menu.etats.insert(x.adresse.clone(), Sonde::Attente);
    crate::reseau::sonder(x.adresse.clone(), format!("https://{}/etat", x.adresse), s.sortie.clone());
}

/// Supprime la rangée choisie (et son cache).
fn supprimer(menu: &mut MenuPrincipal, serveur: &ServeurRes) {
    menu.supprimer = false;
    let Some(k) = menu.choisi.filter(|k| *k < menu.liste.len()) else { return };
    let x = menu.liste.remove(k);
    menu.choisi = None;
    menu.defile = menu.defile.min(menu.liste.len().saturating_sub(RANGEES));
    garder(menu);
    // Le cache du serveur de ce processus reste : il est en usage.
    if x.adresse != serveur.adresse && !menu.liste.iter().any(|y| y.adresse == x.adresse) {
        crate::disque::oublier(&x.adresse);
    }
}

/// Fait l'action d'un bouton de l'accueil.
fn accueil(
    a: Accueil,
    menu: &mut MenuPrincipal,
    s: &Sondes,
    serveur: &ServeurRes,
    (opt, touches): (&mut options::Menu, &mut MessageWriter<ReglerTouche>),
    sortie: &mut MessageWriter<AppExit>,
) {
    match a {
        Accueil::Jouer => {
            let etat = match &serveur.etat {
                Some(Ok((e, ms))) => Some(Sonde::Pret(e.clone(), *ms)),
                _ => None,
            };
            let adresse = serveur.adresse.clone();
            rejoindre(&adresse, etat.as_ref(), serveur, menu, sortie);
        }
        Accueil::Serveurs => menu.ouvrir_liste(But::Jouer, s, serveur),
        Accueil::Editeur => menu.ouvrir_liste(But::Editer, s, serveur),
        Accueil::Options => options::ouvrir_options(opt, touches),
        Accueil::Credits => options::ouvrir_credits(opt, touches),
        Accueil::Quitter => {
            sortie.write(AppExit::Success);
        }
    }
}

/// Clavier : flèches et Entrée à l'accueil et dans la liste, saisie dans la fenêtre.
#[allow(clippy::too_many_arguments)]
fn clavier(
    mut lues: MessageReader<KeyboardInput>,
    mut menu: ResMut<MenuPrincipal>,
    s: Res<Sondes>,
    serveur: Res<ServeurRes>,
    ouv: Res<OuvertureRes>,
    (mut opt, mut touches): (ResMut<options::Menu>, MessageWriter<ReglerTouche>),
    mut commands: Commands,
    mut sortie: MessageWriter<AppExit>,
) {
    let pressees: Vec<KeyboardInput> = lues.read().filter(|e| e.state == ButtonState::Pressed).cloned().collect();
    if !ouv.fini || pressees.is_empty() {
        return;
    }
    let menu = &mut *menu;
    for e in pressees {
        if let Some(p) = menu.pseudo.as_mut() {
            match &e.logical_key {
                Key::Escape => menu.pseudo = None,
                Key::Enter => partir(menu, &serveur, &mut commands, &mut sortie),
                Key::Backspace => {
                    p.ouvrir().pop();
                }
                Key::Space => p.taper(" "),
                Key::Character(c) => p.taper(c),
                _ => {}
            }
            continue;
        }
        if let Some(saisie) = menu.saisie.as_mut() {
            let champ = match saisie.champ {
                Champ::Nom => &mut saisie.nom,
                Champ::Adresse => &mut saisie.adresse,
            };
            match &e.logical_key {
                Key::Escape => menu.saisie = None,
                Key::Enter => valider(menu, &s, &serveur, &mut sortie),
                Key::Tab if saisie.mode != ModeSaisie::Direct => {
                    saisie.champ = if saisie.champ == Champ::Nom { Champ::Adresse } else { Champ::Nom };
                }
                Key::Backspace => {
                    champ.pop();
                    saisie.erreur = None;
                }
                Key::Character(c) if champ.chars().count() < 120 => {
                    champ.extend(c.chars().filter(|x| !x.is_control()));
                    saisie.erreur = None;
                }
                _ => {}
            }
            continue;
        }
        if menu.supprimer {
            match e.logical_key {
                Key::Enter => supprimer(menu, &serveur),
                Key::Escape => menu.supprimer = false,
                _ => {}
            }
            continue;
        }
        let rangees = menu.rangees(&serveur.adresse).len();
        match (menu.ecran, &e.logical_key) {
            (Ecran::Accueil, Key::ArrowDown) => menu.choix = (menu.choix + 1) % ACCUEIL.len(),
            (Ecran::Accueil, Key::ArrowUp) => menu.choix = (menu.choix + ACCUEIL.len() - 1) % ACCUEIL.len(),
            (Ecran::Accueil, Key::Enter) => {
                let a = ACCUEIL[menu.choix].0;
                accueil(a, menu, &s, &serveur, (&mut opt, &mut touches), &mut sortie);
            }
            (Ecran::Serveurs, Key::Escape) => menu.ecran = Ecran::Accueil,
            (Ecran::Serveurs, Key::ArrowDown) if rangees > 0 => {
                let k = menu.choisi.map_or(0, |k| (k + 1).min(rangees - 1));
                choisir_rangee(menu, k);
            }
            (Ecran::Serveurs, Key::ArrowUp) if rangees > 0 => {
                let k = menu.choisi.map_or(0, |k| k.saturating_sub(1));
                choisir_rangee(menu, k);
            }
            (Ecran::Serveurs, Key::Enter) => {
                if let Some(x) = menu.serveur_choisi(&serveur.adresse) {
                    let etat = menu.etats.get(&x.adresse).cloned();
                    rejoindre(&x.adresse, etat.as_ref(), &serveur, menu, &mut sortie);
                }
            }
            (Ecran::Serveurs, Key::Delete) if menu.choisi.is_some() && menu.but == But::Jouer => {
                menu.supprimer = true;
            }
            _ => {}
        }
    }
}

/// Choisit une rangée et la garde visible.
fn choisir_rangee(menu: &mut MenuPrincipal, k: usize) {
    menu.choisi = Some(k);
    if k < menu.defile {
        menu.defile = k;
    } else if k >= menu.defile + RANGEES {
        menu.defile = k + 1 - RANGEES;
    }
}

/// Ce qui se clique : sous une fenêtre ouverte (saisie, pseudo, confirmation), rien d'autre qu'elle, les rangées et les boutons
/// qu'elle recouvre étant toujours sous la souris.
fn devant(menu: &MenuPrincipal, c: Clic) -> bool {
    let de_la_fenetre = matches!(
        c,
        Clic::Champ(_)
            | Clic::SaisieOk
            | Clic::SaisieAnnuler
            | Clic::PseudoOk
            | Clic::PseudoAnnuler
            | Clic::SupprimerOk
            | Clic::SupprimerAnnuler
    );
    de_la_fenetre || (menu.saisie.is_none() && menu.pseudo.is_none() && !menu.supprimer)
}

/// Souris : survol des boutons de l'accueil, clics, molette dans la liste.
#[allow(clippy::too_many_arguments)]
fn cliquer(
    souris: Res<ButtonInput<MouseButton>>,
    molette: Res<bevy::input::mouse::AccumulatedMouseScroll>,
    temps: Res<Time>,
    clics: Query<(&Clic, &RelativeCursorPosition, &InheritedVisibility)>,
    mut menu: ResMut<MenuPrincipal>,
    s: Res<Sondes>,
    serveur: Res<ServeurRes>,
    ouv: Res<OuvertureRes>,
    (mut opt, mut touches): (ResMut<options::Menu>, MessageWriter<ReglerTouche>),
    mut commands: Commands,
    mut sortie: MessageWriter<AppExit>,
) {
    if !ouv.fini {
        return;
    }
    let sous = clics.iter().find(|(c, r, v)| v.get() && r.cursor_over() && devant(&menu, **c)).map(|x| *x.0);
    // Le menu n'est pris en écriture que s'il change : une écriture le marque modifié, et
    // `dessiner` le refait. Refait à chaque image, ses boutons, neufs, n'étaient jamais
    // sous la souris (mis en page après le calcul du survol) : aucun clic n'aboutissait.
    // Survol de l'accueil : le bouton suit la souris.
    if let Some(Clic::Accueil(k)) = sous
        && menu.choix != k
    {
        menu.choix = k;
    }
    if menu.ecran == Ecran::Serveurs && molette.delta.y != 0.0 && menu.saisie.is_none() && menu.pseudo.is_none() {
        let max = menu.rangees(&serveur.adresse).len().saturating_sub(RANGEES);
        let defile = if molette.delta.y < 0.0 { (menu.defile + 1).min(max) } else { menu.defile.saturating_sub(1) };
        if defile != menu.defile {
            menu.defile = defile;
        }
    }
    if !souris.just_pressed(MouseButton::Left) {
        return;
    }
    let Some(clic) = sous else { return };
    let menu = &mut *menu;
    let choisi = menu.serveur_choisi(&serveur.adresse);
    match clic {
        Clic::Accueil(k) => {
            let a = ACCUEIL[k].0;
            accueil(a, menu, &s, &serveur, (&mut opt, &mut touches), &mut sortie);
        }
        Clic::Rangee(k) => {
            let maintenant = temps.elapsed_secs();
            let double = menu.dernier_clic.is_some_and(|(r, t)| r == k && maintenant - t < DOUBLE_CLIC);
            menu.dernier_clic = Some((k, maintenant));
            menu.choisi = Some(k);
            if double && let Some(x) = menu.rangees(&serveur.adresse).get(k).cloned() {
                let etat = menu.etats.get(&x.adresse).cloned();
                rejoindre(&x.adresse, etat.as_ref(), &serveur, menu, &mut sortie);
            }
        }
        Clic::Rejoindre => {
            if let Some(x) = choisi {
                let etat = menu.etats.get(&x.adresse).cloned();
                rejoindre(&x.adresse, etat.as_ref(), &serveur, menu, &mut sortie);
            }
        }
        Clic::Direct | Clic::Ajouter => {
            let direct = clic == Clic::Direct;
            menu.saisie = Some(Saisie {
                mode: if direct { ModeSaisie::Direct } else { ModeSaisie::Ajouter },
                nom: NOM_PAR_DEFAUT.to_owned(),
                adresse: String::new(),
                champ: if direct { Champ::Adresse } else { Champ::Nom },
                erreur: None,
            });
        }
        Clic::Modifier => {
            if let (Some(k), Some(x)) = (menu.choisi, choisi) {
                menu.saisie = Some(Saisie {
                    mode: ModeSaisie::Modifier(k),
                    nom: x.nom,
                    adresse: x.adresse,
                    champ: Champ::Nom,
                    erreur: None,
                });
            }
        }
        Clic::Supprimer if choisi.is_some() => menu.supprimer = true,
        Clic::Supprimer => {}
        Clic::Rafraichir => rafraichir(menu, &s, &serveur),
        Clic::Gerer => menu.ouvrir_liste(But::Jouer, &s, &serveur),
        Clic::Retour => menu.ecran = Ecran::Accueil,
        Clic::Champ(c) => {
            if let Some(x) = menu.saisie.as_mut() {
                x.champ = c;
            }
        }
        Clic::SaisieOk => valider(menu, &s, &serveur, &mut sortie),
        Clic::SaisieAnnuler => menu.saisie = None,
        Clic::PseudoOk => partir(menu, &serveur, &mut commands, &mut sortie),
        Clic::PseudoAnnuler => menu.pseudo = None,
        Clic::SupprimerOk => supprimer(menu, &serveur),
        Clic::SupprimerAnnuler => menu.supprimer = false,
    }
}

/// Montre le menu (au menu, une fois l'écran des sources passé) et le refait quand il change.
fn dessiner(
    mut commands: Commands,
    menu: Res<MenuPrincipal>,
    serveur: Res<ServeurRes>,
    ouv: Res<OuvertureRes>,
    mut racine: Query<(Entity, &mut Node), With<RacineMenuPrincipal>>,
    mut montre: Local<bool>,
) {
    let Ok((r, mut n)) = racine.single_mut() else { return };
    let voulu = serveur.au_menu() && ouv.fini;
    let display = if voulu { Display::Flex } else { Display::None };
    if n.display != display {
        n.display = display;
    }
    if !voulu {
        *montre = false;
        return;
    }
    if *montre && !menu.is_changed() && !serveur.is_changed() {
        return;
    }
    *montre = true;
    commands.entity(r).despawn_children();
    commands.entity(r).with_children(|c| match menu.ecran {
        Ecran::Accueil => accueil_(c, &menu, &serveur),
        Ecran::Serveurs => serveurs_(c, &menu, &serveur.adresse),
    });
    if let Some(p) = &menu.pseudo {
        commands.entity(r).with_children(|c| pseudo_(c, p));
    } else if let Some(s) = &menu.saisie {
        commands.entity(r).with_children(|c| saisie_(c, s));
    } else if menu.supprimer
        && let Some(x) = menu.choisi.and_then(|k| menu.liste.get(k))
    {
        commands.entity(r).with_children(|c| confirmation_(c, x));
    }
}

/// Bouton du menu, dans la charte : cartouche, titre en Jersey 10.
fn bouton(
    clic: Clic,
    libelle: &str,
    (largeur, hauteur, taille): (f32, f32, f32),
    actif: bool,
    choisi: bool,
) -> impl Bundle {
    let couleur = if actif { PAPIER } else { ETEINT };
    (
        clic,
        RelativeCursorPosition::default(),
        Node {
            width: px(largeur),
            height: px(hauteur),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(if choisi && actif { ACTIF } else { PANNEAU }),
        BorderColor::all(if choisi && actif { AMI } else { TRAIT_CLAIR }),
        children![(Text::new(libelle.to_uppercase()), Style::Titre(taille), TextColor(couleur))],
    )
}

/// Écran d'accueil.
fn accueil_(c: &mut ChildSpawnerCommands, menu: &MenuPrincipal, serveur: &ServeurRes) {
    c.spawn(Node { height: px(110), ..default() });
    c.spawn((titre("La Bataille de France", 96.0), TextShadow { offset: Vec2::new(0.0, 4.0), color: ENCRE }));
    c.spawn((
        Node { width: px(480), height: px(1), margin: UiRect::top(px(22)), ..default() },
        BackgroundColor(TRAIT_CLAIR),
    ));
    // Message du retour d'une partie (connexion perdue), ou d'un refus.
    let message = menu.message.clone().unwrap_or_default();
    c.spawn((
        Node { height: px(56), margin: UiRect::top(px(10)), align_items: AlignItems::FlexStart, ..default() },
        children![(texte(message, 20.0, KO), sur_la_scene())],
    ));
    c.spawn(Node {
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        row_gap: px(14),
        ..default()
    })
    .with_children(|b| {
        for (k, (a, libelle)) in ACCUEIL.iter().enumerate() {
            let jouer = *a == Accueil::Jouer;
            let taille = if jouer { (460.0, 70.0, 40.0) } else { (460.0, 58.0, 32.0) };
            b.spawn(bouton(Clic::Accueil(k), libelle, taille, true, menu.choix == k));
            if jouer {
                b.spawn(etat_officiel(serveur));
            }
        }
    });
    let pied = |gauche: Option<f32>, droite: Option<f32>| Node {
        position_type: PositionType::Absolute,
        bottom: px(18),
        left: gauche.map_or(Val::Auto, px),
        right: droite.map_or(Val::Auto, px),
        ..default()
    };
    c.spawn((
        texte(format!("Client {}", env!("CARGO_PKG_VERSION")), 20.0, DOUX),
        pied(Some(26.0), None),
        sur_la_scene(),
    ));
    c.spawn((
        texte("Flèches : choisir · Entrée : valider", 20.0, DOUX),
        Node { position_type: PositionType::Absolute, bottom: px(18), ..default() },
        sur_la_scene(),
    ));
    c.spawn((
        texte("Jeu libre · AGPL-3.0 · labatailledefrance.fr", 20.0, DOUX),
        pied(None, Some(26.0)),
        sur_la_scene(),
    ));
}

/// Texte posé sur la scène du fond : sur fond uni en contraste élevé (transparent sinon).
fn sur_la_scene() -> impl Bundle {
    (BackgroundColor(Color::NONE), super::acces::EtiquetteCarte)
}

/// Ligne d'état du serveur sous Jouer.
fn etat_officiel(serveur: &ServeurRes) -> impl Bundle {
    let nom = if serveur.adresse == OFFICIEL { "Serveur officiel".to_owned() } else { serveur.adresse.clone() };
    let (t, couleur) = match &serveur.etat {
        None => (format!("{nom} · interrogation…"), DOUX),
        Some(Ok((e, _))) if !e.compatible() => (format!("{nom} · version différente (serveur {})", e.serveur), CUIVRE),
        Some(Ok((e, _))) if e.plein() => (format!("{nom} · plein · {}", e.en_joueurs()), CUIVRE),
        Some(Ok((e, _))) => (format!("{nom} · en ligne · {}", e.en_joueurs()), AMI),
        Some(Err(_)) => (format!("{nom} · injoignable"), KO),
    };
    (texte(t, 20.0, couleur), Node { margin: UiRect::vertical(px(-4)), ..default() }, sur_la_scene())
}

/// Liste des serveurs : personnalisés (à rejoindre), ou du contenu de l'éditeur (le serveur
/// de ce processus, `officiel`, en tête).
fn serveurs_(c: &mut ChildSpawnerCommands, menu: &MenuPrincipal, officiel: &str) {
    let editer = menu.but == But::Editer;
    let (nom, aide) = if editer {
        ("Éditeur de scénario", "Le contenu (catalogue, modèles) vient du serveur choisi · Double clic : éditer")
    } else {
        ("Serveurs personnalisés", "Double clic : rejoindre · la liste est gardée sur cette machine")
    };
    let rangees = menu.rangees(officiel);
    c.spawn(Node { height: px(70), ..default() });
    c.spawn(cartouche(Node { width: px(1140), ..default() })).insert(BackgroundColor(ENCRE)).with_children(|p| {
        p.spawn(interieur(UiRect::axes(px(30), px(24)), FlexDirection::Column, 10.0)).with_children(|i| {
            i.spawn((titre(nom, 40.0), Node { align_self: AlignSelf::Center, ..default() }));
            i.spawn((texte(aide, 20.0, DOUX), Node { align_self: AlignSelf::Center, ..default() }));
            // Liste.
            i.spawn((
                Node {
                    height: px(484),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(6),
                    padding: UiRect::all(px(6)),
                    border: UiRect::all(px(1)),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BorderColor::all(TRAIT),
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.25)),
            ))
            .with_children(|l| {
                if rangees.is_empty() {
                    l.spawn((
                        texte("Aucun serveur : « Ajouter un serveur » en garde un ici.", 22.0, DOUX),
                        Node { align_self: AlignSelf::Center, margin: UiRect::top(px(180)), ..default() },
                    ));
                }
                for (k, x) in rangees.iter().enumerate().skip(menu.defile).take(RANGEES) {
                    rangee(l, k, x, menu.etats.get(&x.adresse), menu.choisi == Some(k));
                }
            });
            if let Some(m) = &menu.message {
                i.spawn((texte(m.clone(), 20.0, KO), Node { align_self: AlignSelf::Center, ..default() }));
            }
            let choisi = menu.choisi.is_some();
            let taille = (255.0, 48.0, 26.0);
            if editer {
                // Les serveurs s'ajoutent dans la liste des serveurs personnalisés.
                i.spawn(Node { column_gap: px(12), justify_content: JustifyContent::Center, ..default() })
                    .with_children(|b| {
                        b.spawn(bouton(Clic::Rejoindre, "Éditer", taille, choisi, false));
                        b.spawn(bouton(Clic::Gerer, "Gérer les serveurs", taille, true, false));
                        b.spawn(bouton(Clic::Rafraichir, "Rafraîchir", taille, true, false));
                        b.spawn(bouton(Clic::Retour, "Retour", taille, true, false));
                    });
                return;
            }
            i.spawn(Node { column_gap: px(12), justify_content: JustifyContent::Center, ..default() }).with_children(
                |b| {
                    b.spawn(bouton(Clic::Rejoindre, "Rejoindre", taille, choisi, false));
                    b.spawn(bouton(Clic::Direct, "Connexion directe", taille, true, false));
                    b.spawn(bouton(Clic::Ajouter, "Ajouter un serveur", taille, true, false));
                },
            );
            i.spawn(Node { column_gap: px(12), justify_content: JustifyContent::Center, ..default() }).with_children(
                |b| {
                    b.spawn(bouton(Clic::Modifier, "Modifier", taille, choisi, false));
                    b.spawn(bouton(Clic::Supprimer, "Supprimer", taille, choisi, false));
                    b.spawn(bouton(Clic::Rafraichir, "Rafraîchir", taille, true, false));
                    b.spawn(bouton(Clic::Retour, "Retour", taille, true, false));
                },
            );
        });
    });
}

/// Rangée d'un serveur : signal, nom, adresse, état ; joueurs et latence à droite.
fn rangee(l: &mut ChildSpawnerCommands, k: usize, x: &Serveur, sonde: Option<&Sonde>, choisi: bool) {
    let (etat, couleur, droite) = match sonde {
        None | Some(Sonde::Attente) => ("Interrogation…".to_owned(), DOUX, None),
        Some(Sonde::Erreur(_)) => ("Hors ligne : injoignable".to_owned(), KO, None),
        Some(Sonde::Pret(e, _)) if !e.compatible() => {
            (format!("Version différente : serveur {}, ce client ne le joint pas", e.serveur), CUIVRE, None)
        }
        Some(Sonde::Pret(e, ms)) => {
            let (etat, couleur) = if e.plein() { ("Plein : aucune place", CUIVRE) } else { ("En ligne", AMI) };
            (etat.to_owned(), couleur, Some((e.en_joueurs(), format!("{ms} ms"))))
        }
    };
    let barres = match sonde {
        Some(Sonde::Pret(e, ms)) if e.compatible() => match ms {
            0..30 => 5,
            30..60 => 4,
            60..100 => 3,
            100..200 => 2,
            _ => 1,
        },
        _ => 0,
    };
    l.spawn((
        Clic::Rangee(k),
        RelativeCursorPosition::default(),
        Node {
            height: px(88),
            flex_shrink: 0.0,
            padding: UiRect::axes(px(16), px(6)),
            column_gap: px(14),
            align_items: AlignItems::Center,
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(if choisi { ACTIF } else { Color::NONE }),
        BorderColor::all(if choisi { AMI } else { Color::NONE }),
    ))
    .with_children(|r| {
        // Signal : cinq barres, celles de la latence en bleu.
        r.spawn(Node {
            width: px(44),
            height: px(36),
            align_items: AlignItems::FlexEnd,
            column_gap: px(3),
            ..default()
        })
        .with_children(|s| {
            for b in 0..5 {
                s.spawn((
                    Node { width: px(6), height: px(8.0 + 6.5 * b as f32), ..default() },
                    BackgroundColor(if b < barres { AMI } else { TRAIT }),
                ));
            }
        });
        r.spawn(Node { flex_direction: FlexDirection::Column, flex_grow: 1.0, ..default() }).with_children(|t| {
            t.spawn(texte(x.nom.clone(), 28.0, PAPIER));
            t.spawn(texte(x.adresse.clone(), 20.0, DOUX));
            t.spawn(texte(etat, 20.0, couleur));
        });
        if let Some((j, ms)) = droite {
            r.spawn(Node { flex_direction: FlexDirection::Column, align_items: AlignItems::FlexEnd, ..default() })
                .with_children(|d| {
                    d.spawn(texte(j, 24.0, PAPIER));
                    d.spawn(texte(ms, 20.0, DOUX));
                });
        }
    });
}

/// Voile et cartouche d'une fenêtre par-dessus le menu.
fn fenetre(c: &mut ChildSpawnerCommands, largeur: f32, contenu: impl FnOnce(&mut ChildSpawnerCommands)) {
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(ENCRE.with_alpha(0.7)),
        GlobalZIndex(1060),
    ))
    .with_children(|v| {
        v.spawn(cartouche(Node { width: px(largeur), ..default() })).insert(BackgroundColor(ENCRE)).with_children(
            |p| {
                p.spawn(interieur(UiRect::axes(px(32), px(26)), FlexDirection::Column, 10.0)).with_children(contenu);
            },
        );
    });
}

/// Fenêtre de saisie : ajouter, modifier, connexion directe.
fn saisie_(c: &mut ChildSpawnerCommands, s: &Saisie) {
    let titre_ = match s.mode {
        ModeSaisie::Ajouter => "Ajouter un serveur",
        ModeSaisie::Modifier(_) => "Modifier le serveur",
        ModeSaisie::Direct => "Connexion directe",
    };
    fenetre(c, 660.0, |f| {
        f.spawn((
            titre(titre_, 32.0),
            Node { align_self: AlignSelf::Center, margin: UiRect::bottom(px(8)), ..default() },
        ));
        let champ = |f: &mut ChildSpawnerCommands, ch: Champ, libelle: &str, valeur: &str| {
            f.spawn((Text::new(libelle.to_uppercase()), Style::Titre(22.0), TextColor(DOUX)));
            let actif = s.champ == ch;
            let curseur = if actif { "_" } else { "" };
            f.spawn((
                Clic::Champ(ch),
                RelativeCursorPosition::default(),
                Node { padding: UiRect::axes(px(10), px(6)), border: UiRect::all(px(1)), ..default() },
                BackgroundColor(ENCRE),
                BorderColor::all(if actif { AMI } else { TRAIT_CLAIR }),
                children![texte(format!("{valeur}{curseur}"), 26.0, PAPIER)],
            ));
        };
        if s.mode != ModeSaisie::Direct {
            champ(f, Champ::Nom, "Nom du serveur", &s.nom);
        }
        champ(f, Champ::Adresse, "Adresse", &s.adresse);
        f.spawn(texte(
            "Le nom de l'hôte du serveur, joint en HTTPS, comme srv.labatailledefrance.fr (un port s'écrit après « : »).",
            18.0,
            DOUX,
        ));
        f.spawn((texte(s.erreur.clone().unwrap_or_default(), 20.0, KO), Node { min_height: px(24), ..default() }));
        let ok = if s.mode == ModeSaisie::Direct { "Rejoindre" } else { "Terminé" };
        f.spawn(Node { column_gap: px(12), justify_content: JustifyContent::Center, ..default() }).with_children(|b| {
            b.spawn(bouton(Clic::SaisieOk, ok, (280.0, 48.0, 26.0), true, false));
            b.spawn(bouton(Clic::SaisieAnnuler, "Annuler", (280.0, 48.0, 26.0), true, false));
        });
        f.spawn(texte("Tab : changer de champ · Entrée : valider · Échap : annuler", 18.0, DOUX));
    });
}

/// Fenêtre du pseudo.
fn pseudo_(c: &mut ChildSpawnerCommands, p: &ChoixPseudo) {
    fenetre(c, 660.0, |f| {
        f.spawn((
            titre("Votre pseudo", 32.0),
            Node { align_self: AlignSelf::Center, margin: UiRect::bottom(px(8)), ..default() },
        ));
        f.spawn((
            Node { padding: UiRect::axes(px(10), px(6)), border: UiRect::all(px(1)), ..default() },
            BackgroundColor(ENCRE),
            BorderColor::all(AMI),
            children![texte(format!("{}_", p.texte), 26.0, if p.propose { DOUX } else { PAPIER })],
        ));
        f.spawn(texte(
            "C'est lui que les autres joueurs voient dans la discussion. Il n'est pas réservé : un autre peut avoir le même.",
            18.0,
            DOUX,
        ));
        f.spawn(Node { column_gap: px(12), justify_content: JustifyContent::Center, ..default() }).with_children(|b| {
            b.spawn(bouton(Clic::PseudoOk, "Rejoindre", (280.0, 48.0, 26.0), true, false));
            b.spawn(bouton(Clic::PseudoAnnuler, "Annuler", (280.0, 48.0, 26.0), true, false));
        });
        f.spawn(texte("Entrée : rejoindre · Échap : annuler", 18.0, DOUX));
    });
}

/// Confirmation de la suppression d'un serveur.
fn confirmation_(c: &mut ChildSpawnerCommands, x: &Serveur) {
    fenetre(c, 660.0, |f| {
        f.spawn((titre("Supprimer ce serveur ?", 32.0), Node { align_self: AlignSelf::Center, ..default() }));
        f.spawn((
            texte(format!("« {} » sera retiré de la liste, avec ses données en cache.", x.nom), 22.0, PAPIER),
            Node { align_self: AlignSelf::Center, ..default() },
        ));
        f.spawn(Node { column_gap: px(12), justify_content: JustifyContent::Center, ..default() }).with_children(|b| {
            b.spawn(bouton(Clic::SupprimerOk, "Supprimer", (280.0, 48.0, 26.0), true, false));
            b.spawn(bouton(Clic::SupprimerAnnuler, "Annuler", (280.0, 48.0, 26.0), true, false));
        });
    });
}

#[cfg(test)]
pub(crate) mod essai;
