//! Recherche d'une ressource, en tête de l'affichage Logistique (G-03, D-05) : un champ où taper quelques lettres, les
//! ressources qui y répondent, puis ce qu'il reste de celle qu'on choisit et où, dans le monde entier. Tant qu'elle
//! est cherchée, ce résultat prend la place des transports et des dépôts ; un clic sur un endroit y mène. La logique pure
//! est dans [`crate::recherche`].
//!
//! Le champ prend le clavier : ce qu'on y tape ne donne ni ordre ni mouvement de caméra. Entrée choisit la première
//! ressource proposée ; Échap rend le clavier.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::IdRessource;
use beta1_common::protocol::{EndroitVu, Garde, TICKS_PER_SECOND, Trouvailles};

use super::Affichage;
use super::alertes::{Aller, Vers};
use super::logistique::ListeDepots;
use super::renvois::Renvoi;
use super::transports::ListeTransports;
use crate::app::{SelectionRes, StateRes, VueRes};
use crate::charte::*;
use crate::encyclopedie::{Rubrique, entree};
use crate::recherche::{Abonnement, Ligne, MAX_LETTRES, Resultat, proposees, resultat};
use crate::reseau::Connection;
use crate::state::ConnectionStatus;

/// Recherche en cours.
#[derive(Resource, Default)]
pub(super) struct Recherche {
    /// Ce qui est tapé ; `None` : le champ n'a pas le clavier.
    saisie: Option<String>,
    /// Ressource cherchée.
    ressource: Option<IdRessource>,
}

/// Le champ de saisie, et son texte.
#[derive(Component)]
pub(super) struct ChampRecherche;
#[derive(Component)]
pub(super) struct TexteRecherche;

/// Ressources proposées, puis ce qu'il reste de celle qu'on cherche.
#[derive(Component)]
pub(super) struct ListeRecherche;

/// Ce que fait un clic dans la liste.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) enum BoutonRecherche {
    /// Cherche cette ressource.
    Chercher(IdRessource),
    /// Ne cherche plus rien.
    Fermer,
    /// Mène à cet endroit.
    Aller(Vers),
}

/// Le champ, sous le titre du panneau.
pub(super) fn champ() -> impl Bundle {
    (
        ChampRecherche,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(8), px(4)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(ENCRE),
        BorderColor::all(TRAIT_CLAIR),
        children![(TexteRecherche, texte("", 19.0, DOUX))],
    )
}

/// Le clavier va au champ tant qu'il l'a : les touches qu'il prend ne sont plus pressées pour le reste du jeu. Il le
/// rend hors de l'affichage Logistique, et quand le menu s'ouvre.
pub(super) fn clavier(
    mut lues: MessageReader<KeyboardInput>,
    mut touches: ResMut<ButtonInput<KeyCode>>,
    (a, menu): (Res<Affichage>, Res<super::options::Menu>),
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    mut recherche: ResMut<Recherche>,
) {
    if recherche.saisie.is_none() {
        lues.clear();
        return;
    }
    if *a != Affichage::Logistique || menu.ouvert {
        recherche.saisie = None;
        lues.clear();
        return;
    }
    for e in lues.read().filter(|e| e.state == ButtonState::Pressed) {
        let Some(tape) = recherche.saisie.as_mut() else { break };
        match &e.logical_key {
            Key::Escape => recherche.saisie = None,
            Key::Enter => {
                let noms = state.0.catalogue.as_ref().zip(sel.textes.as_ref());
                if let Some(r) = noms.and_then(|(c, t)| proposees(c, t, tape).first().copied()) {
                    *recherche = Recherche { saisie: None, ressource: Some(r) };
                }
            }
            k => {
                if !taper(tape, k, MAX_LETTRES) {
                    continue;
                }
            }
        }
        touches.reset(e.key_code);
    }
}

/// Tape `k` dans un champ de `max` lettres au plus. Faux : cette touche (F1 à F12, flèches) garde son rôle.
pub(super) fn taper(tape: &mut String, k: &Key, max: usize) -> bool {
    match k {
        Key::Backspace => {
            tape.pop();
        }
        Key::Space => tape.push(' '),
        Key::Character(c) => tape.extend(c.chars().filter(|x| !x.is_control())),
        _ => return false,
    }
    if let Some((fin, _)) = tape.char_indices().nth(max) {
        tape.truncate(fin);
    }
    true
}

/// Clic sur le champ, une proposition, un endroit ; ailleurs, le champ rend le clavier.
pub(super) fn cliquer(
    a: Res<Affichage>,
    souris: Res<ButtonInput<MouseButton>>,
    mut recherche: ResMut<Recherche>,
    mut aller: Aller,
    champs: Query<&RelativeCursorPosition, With<ChampRecherche>>,
    mut boutons: Query<(&BoutonRecherche, &RelativeCursorPosition, &mut BackgroundColor)>,
) {
    if *a != Affichage::Logistique {
        return;
    }
    let mut vise = None;
    for (b, r, mut fond) in &mut boutons {
        let dessus = r.cursor_over();
        fond.set_if_neq(BackgroundColor(if dessus { ACTIF } else { CADRE }));
        if dessus {
            vise = Some(*b);
        }
    }
    if !souris.just_pressed(MouseButton::Left) {
        return;
    }
    if champs.iter().any(|r| r.cursor_over()) {
        recherche.saisie.get_or_insert_default();
        return;
    }
    if recherche.saisie.is_some() {
        recherche.saisie = None;
    }
    match vise {
        Some(BoutonRecherche::Chercher(r)) => recherche.ressource = Some(r),
        Some(BoutonRecherche::Fermer) => recherche.ressource = None,
        Some(BoutonRecherche::Aller(v)) => aller.vers(v),
        None => {}
    }
}

/// Dit au serveur ce qu'il doit chercher : rien hors de l'affichage Logistique.
pub(super) fn demander(
    connection: Option<NonSend<Connection>>,
    (state, a, recherche): (Res<StateRes>, Res<Affichage>, Res<Recherche>),
    mut abonnement: Local<Abonnement>,
) {
    let Some(connection) = connection else { return };
    if state.0.status != ConnectionStatus::Connected {
        abonnement.oublier();
        return;
    }
    let voulue = recherche.ressource.filter(|_| *a == Affichage::Logistique);
    let Some(m) = abonnement.message(voulue) else { return };
    if !connection.send(&m.encode()) {
        warn!("recherche non envoyée");
        abonnement.oublier();
    }
}

/// Ce que montre la liste.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Contenu {
    /// Ressources proposées, et leur nom ; `None` : rien n'est tapé.
    proposees: Option<Vec<(IdRessource, String)>>,
    /// La ressource cherchée, son nom, et ce qu'il en reste une fois que le serveur l'a dit.
    cherchee: Option<(IdRessource, String, Option<Resultat>)>,
}

/// Noms des endroits trouvés : trouver un lieu d'après sa place est long, et ils sont jusqu'à soixante-quatre.
#[derive(Default)]
pub(super) struct Noms {
    /// Les trouvailles qu'ils nomment, et la seconde de jeu où ils ont été cherchés.
    de: Option<(u64, Trouvailles)>,
    noms: Vec<String>,
}

impl Noms {
    /// Les noms des endroits de `t`, cherchés de nouveau quand elles changent, et à chaque `seconde`.
    fn de(&mut self, seconde: u64, t: &Trouvailles, nom: impl Fn(&EndroitVu) -> String) -> &[String] {
        if self.de.as_ref().is_none_or(|(s, x)| *s != seconde || x != t) {
            self.noms = t.gros.iter().map(nom).collect();
            self.de = Some((seconde, t.clone()));
        }
        &self.noms
    }
}

/// Où mène un endroit : un véhicule ou un navire se choisit et se suit, on va voir un dépôt.
fn vers(l: &Ligne) -> Option<Vers> {
    match l.garde {
        Garde::Vehicule(n) | Garde::Cale(n) => Some(Vers::Unite(n)),
        Garde::Depot(_) | Garde::Mairie(_) | Garde::Fosse(_) => l.pos.map(Vers::Lieu),
    }
}

/// Texte du champ, et la liste, refaite quand ce qu'elle montre change.
#[allow(clippy::type_complexity)]
pub(super) fn montrer(
    (a, recherche): (Res<Affichage>, Res<Recherche>),
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    (vue, lieux): (Res<VueRes>, Res<crate::carte_lieux::CarteLieux>),
    mut commands: Commands,
    (mut champ, liste): (Query<(&mut Text, &mut TextColor), With<TexteRecherche>>, Query<Entity, With<ListeRecherche>>),
    mut autres: Query<&mut Node, Or<(With<ListeTransports>, With<ListeDepots>)>>,
    (mut faite, mut noms): (Local<Contenu>, Local<Noms>),
) {
    if *a != Affichage::Logistique {
        return;
    }
    let s = &state.0;
    let (Some(c), Some(textes), Some(v), Ok(e)) = (&s.catalogue, &sel.textes, &vue.0, liste.single()) else { return };
    let (mot, couleur) = match &recherche.saisie {
        Some(tape) => (format!("{tape}_"), PAPIER),
        None => ("Chercher une ressource : F-34, eau, obus…".to_owned(), DOUX),
    };
    for (mut t, mut k) in &mut champ {
        t.set_if_neq(Text(mot.clone()));
        k.set_if_neq(TextColor(couleur));
    }
    let nommer = |r: IdRessource| (r, textes.nom_ressource(c, r));
    let tape = recherche.saisie.as_deref().filter(|t| !t.trim().is_empty());
    let seconde = s.tick.unwrap_or_default() / u64::from(TICKS_PER_SECOND);
    let mut trouvailles = |r: IdRessource| {
        let t = s.trouvailles.as_ref().filter(|t| t.ressource == r.0)?;
        let noms = noms.de(seconde, t, |x| lieux.nom_des_stocks(s, textes, x));
        Some(resultat(t, c, v.centre, noms))
    };
    let voulu = Contenu {
        proposees: tape.map(|t| proposees(c, textes, t).into_iter().map(nommer).collect()),
        cherchee: recherche.ressource.map(|r| (r, nommer(r).1, trouvailles(r))),
    };
    if *faite == voulu {
        return;
    }
    let d = if voulu.cherchee.is_some() { Display::None } else { Display::Flex };
    for mut n in &mut autres {
        if n.display != d {
            n.display = d;
        }
    }
    commands.entity(e).despawn_children();
    commands.entity(e).with_children(|l| remplir(l, &voulu));
    *faite = voulu;
}

/// Refait la liste.
fn remplir(l: &mut ChildSpawnerCommands, x: &Contenu) {
    for (r, nom) in x.proposees.iter().flatten() {
        l.spawn((bouton(BoutonRecherche::Chercher(*r), nom.clone(), String::new()), fiche(*r)));
    }
    if x.proposees.as_ref().is_some_and(Vec::is_empty) {
        l.spawn(texte("Aucune ressource de ce nom.", 17.0, DOUX));
    }
    let Some((r, nom, resultat)) = &x.cherchee else { return };
    l.spawn((bouton(BoutonRecherche::Fermer, nom.clone(), "Fermer".to_owned()), fiche(*r)));
    let Some(r) = resultat else {
        l.spawn(texte("Recherche en cours…", 17.0, DOUX));
        return;
    };
    l.spawn(texte(r.total.clone(), 17.0, PAPIER));
    for x in &r.lignes {
        let nom = if x.ferme { format!("{} · fermé", x.nom) } else { x.nom.clone() };
        let detail = format!("{} · {}", x.quantite, x.ou);
        match vers(x) {
            Some(v) => l.spawn(bouton(BoutonRecherche::Aller(v), nom, detail)),
            None => l.spawn(rangee(nom, detail)),
        };
    }
    if let Some(autres) = &r.autres {
        l.spawn(texte(autres.clone(), 17.0, DOUX));
    }
}

/// Alt + clic mène à la fiche de cette ressource.
fn fiche(r: IdRessource) -> Renvoi {
    Renvoi(entree(Rubrique::Ressources, r.0))
}

/// Une ligne : son nom à gauche, son détail à droite.
pub(super) fn rangee(nom: String, detail: String) -> impl Bundle {
    (
        Node {
            width: percent(100),
            justify_content: JustifyContent::SpaceBetween,
            column_gap: px(12),
            padding: UiRect::axes(px(8), px(3)),
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
        children![texte(nom, 17.0, PAPIER), texte(detail, 17.0, DOUX)],
    )
}

/// Une ligne à cliquer.
fn bouton(action: BoutonRecherche, nom: String, detail: String) -> impl Bundle {
    (action, RelativeCursorPosition::default(), rangee(nom, detail))
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;

    /// Un monde où le champ a le clavier.
    fn monde(affichage: Affichage) -> World {
        let mut w = World::new();
        w.init_resource::<bevy::ecs::message::Messages<KeyboardInput>>();
        w.init_resource::<ButtonInput<KeyCode>>();
        w.init_resource::<super::super::options::Menu>();
        w.init_resource::<StateRes>();
        w.init_resource::<SelectionRes>();
        w.insert_resource(affichage);
        w.insert_resource(Recherche { saisie: Some(String::new()), ressource: None });
        w
    }

    fn presser(w: &mut World, code: KeyCode, touche: Key) {
        w.resource_mut::<ButtonInput<KeyCode>>().press(code);
        w.write_message(KeyboardInput {
            key_code: code,
            logical_key: touche,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
    }

    fn pressee(w: &World, code: KeyCode) -> bool {
        w.resource::<ButtonInput<KeyCode>>().pressed(code)
    }

    #[test]
    fn ce_qu_on_tape_ne_commande_rien() {
        let mut w = monde(Affichage::Logistique);
        for (code, touche) in
            [(KeyCode::KeyF, Key::Character("F".into())), (KeyCode::Space, Key::Space), (KeyCode::F1, Key::F1)]
        {
            presser(&mut w, code, touche);
        }
        w.run_system_once(clavier).unwrap();
        assert_eq!(w.resource::<Recherche>().saisie.as_deref(), Some("F "));
        assert_eq!([KeyCode::KeyF, KeyCode::Space, KeyCode::F1].map(|k| pressee(&w, k)), [false, false, true]);
        // Échap rend le clavier, sans ouvrir le menu ; la touche suivante est au jeu.
        let mut w = monde(Affichage::Logistique);
        presser(&mut w, KeyCode::Escape, Key::Escape);
        presser(&mut w, KeyCode::KeyZ, Key::Character("z".into()));
        w.run_system_once(clavier).unwrap();
        assert!(w.resource::<Recherche>().saisie.is_none());
        assert_eq!([KeyCode::Escape, KeyCode::KeyZ].map(|k| pressee(&w, k)), [false, true]);
    }

    #[test]
    fn les_noms_ne_sont_pas_cherches_a_chaque_image() {
        let cherches = std::cell::Cell::new(0);
        let nom = |e: &EndroitVu| {
            cherches.set(cherches.get() + 1);
            format!("{:?}", e.garde)
        };
        let t = |quantite| {
            let pos = None;
            Trouvailles::nouvelles(1, vec![EndroitVu { garde: Garde::Cale(4), pos, quantite, ferme: false }])
        };
        let mut n = Noms::default();
        for (seconde, quantite, combien) in [(7, 1.0, 1), (7, 1.0, 1), (7, 2.0, 2), (8, 2.0, 3)] {
            assert_eq!(n.de(seconde, &t(quantite), nom), ["Cale(4)"]);
            assert_eq!(cherches.get(), combien);
        }
    }

    #[test]
    fn hors_de_la_logistique_le_clavier_est_au_jeu() {
        let mut w = monde(Affichage::Commandement);
        presser(&mut w, KeyCode::KeyZ, Key::Character("z".into()));
        w.run_system_once(clavier).unwrap();
        assert!(pressee(&w, KeyCode::KeyZ) && w.resource::<Recherche>().saisie.is_none());
    }
}
