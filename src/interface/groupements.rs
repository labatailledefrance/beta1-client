//! Groupements tactiques (D-01) : au panneau de sélection, de quoi en former un avec ce qui est choisi, d'où que ça vienne,
//! ou le quitter ; au menu Organigramme, leur liste, pour les choisir, y ajouter la sélection, les renommer ou les dissoudre.
//! Leur contrôle exclusif se prend comme celui d'un régiment ([`super::verrou`]). La logique pure est dans
//! [`crate::groupements`].
//!
//! Le nom se tape au clavier, que le champ prend tant qu'il l'a : Entrée le donne, Échap y renonce.

use std::collections::{BTreeMap, BTreeSet};

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::geo::Pos;
use beta1_common::protocol::{CibleVerrou, Consigne, MAX_NOM_GROUPEMENT, Regroupement, nom_valide};

use super::Suivi;
use crate::annonces::{Annonce, Annoncer};
use crate::app::{Choisir, SelectionRes, Viser};
use crate::charte::*;
use crate::groupements::{quitter, rejoindre};
use crate::reseau::Connection;
use crate::sons::Retour;
use crate::state::{ClientState, StateRes};

/// À quoi sert le nom qu'on tape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum But {
    /// La sélection rejoint le groupement de ce nom, créé au besoin.
    Former,
    /// Ce groupement prend ce nom.
    Renommer(u32),
}

/// Ce que le joueur est en train de faire.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub(super) struct Saisie {
    /// Le nom qui se tape ; `None` : le champ n'a pas le clavier.
    nom: Option<(But, String)>,
    /// Entrée vient d'être pressée.
    valide: bool,
    /// Le groupement qu'un second clic dissout.
    a_dissoudre: Option<u32>,
}

/// Ce que fait un clic.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoutonGroupement {
    Nommer(But),
    Valider,
    Annuler,
    /// La sélection quitte le sien.
    Quitter,
    /// Ce groupement devient la sélection.
    Choisir(u32),
    /// La sélection l'y rejoint.
    Ajouter(u32),
    /// La caméra y va.
    Voir(u32),
    Dissoudre(u32),
}

/// Le champ : y cliquer ne lui ôte pas le clavier.
#[derive(Component)]
pub(super) struct ChampNom;

/// Le nom qui se tape, et pourquoi il ne va pas.
#[derive(Debug, Clone, PartialEq)]
struct Champ {
    nom: String,
    refus: Option<String>,
}

/// Ce que le panneau de sélection en dit.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Etat {
    /// Elle a de quoi former un groupement.
    groupable: bool,
    /// Le nom de celui dont elle est toute.
    nom: Option<String>,
    /// Une unité au moins en a un à quitter.
    membre: bool,
    champ: Option<Champ>,
}

/// Une ligne du menu.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Ligne {
    numero: u32,
    nom: String,
    effectif: u32,
    /// Il est toute la sélection.
    choisi: bool,
    /// La sélection peut l'y rejoindre.
    ajouter: bool,
    /// Un second clic le dissout.
    a_dissoudre: bool,
    champ: Option<Champ>,
}

/// Ce qui peut être d'un groupement, dans la sélection : tout sauf les trains, qui n'obéissent qu'à leur gare.
fn groupables(s: &ClientState, sel: &SelectionRes) -> BTreeSet<u32> {
    let trains = s.trains_parmi(&sel.selection.0);
    sel.selection.0.iter().copied().filter(|n| !trains.contains(n)).collect()
}

/// Pourquoi ce nom ne va pas ; rien tant que rien n'est tapé.
fn refus(s: &ClientState, unites: &BTreeSet<u32>, but: But, nom: &str) -> Option<String> {
    match but {
        But::Former => s.groupements.refus(unites, nom),
        But::Renommer(n) => {
            let pris = s.groupements.tous().iter().any(|g| g.nom == nom && g.numero != n);
            if pris { Some("Ce nom est déjà pris".to_owned()) } else { s.groupements.refus(&BTreeSet::new(), nom) }
        }
    }
}

fn champ(s: &ClientState, unites: &BTreeSet<u32>, saisie: &Saisie, but: But) -> Option<Champ> {
    let (_, nom) = saisie.nom.as_ref().filter(|x| x.0 == but)?;
    let refus = if nom.trim().is_empty() { None } else { refus(s, unites, but, nom.trim()) };
    Some(Champ { nom: nom.clone(), refus })
}

/// Ce que le panneau de sélection dit de ce qui est choisi.
pub(super) fn etat(s: &ClientState, sel: &SelectionRes, saisie: &Saisie) -> Etat {
    let unites = groupables(s, sel);
    Etat {
        groupable: !unites.is_empty(),
        nom: s.groupements.commun(&unites).map(|g| g.nom.clone()),
        membre: unites.iter().any(|u| s.groupements.de(*u).is_some()),
        champ: champ(s, &unites, saisie, But::Former),
    }
}

/// Tous les groupements, pour le menu.
pub(super) fn lignes(s: &ClientState, sel: &SelectionRes, saisie: &Saisie) -> Vec<Ligne> {
    let unites = groupables(s, sel);
    let commun = s.groupements.commun(&unites).map(|g| g.numero);
    let ligne = |g: &beta1_common::protocol::GroupementVue| {
        let dedans = commun == Some(g.numero);
        let effectif = g.unites.len();
        Ligne {
            numero: g.numero,
            nom: g.nom.clone(),
            effectif,
            choisi: dedans && unites.len() == effectif as usize,
            ajouter: !unites.is_empty() && !dedans && s.groupements.refus(&unites, &g.nom).is_none(),
            a_dissoudre: saisie.a_dissoudre == Some(g.numero),
            champ: champ(s, &unites, saisie, But::Renommer(g.numero)),
        }
    };
    s.groupements.tous().iter().map(ligne).collect()
}

fn rang() -> Node {
    Node { flex_wrap: FlexWrap::Wrap, column_gap: px(8), row_gap: px(3), align_items: AlignItems::Center, ..default() }
}

/// La ligne du panneau de sélection.
pub(super) fn ligne(p: &mut ChildSpawnerCommands, x: &Etat) {
    if !x.groupable {
        return;
    }
    if let Some(c) = &x.champ {
        ecrire_champ(p, c, "Former");
        return;
    }
    p.spawn(rang()).with_children(|l| {
        if let Some(nom) = &x.nom {
            l.spawn(texte(format!("Groupement « {nom} »"), 17.0, DOUX));
        }
        if x.membre {
            bouton(l, BoutonGroupement::Quitter, "Quitter le groupement", CADRE);
        }
        bouton(l, BoutonGroupement::Nommer(But::Former), "Former un groupement", CADRE);
    });
}

/// Le champ où taper le nom, et ses deux boutons ; dessous, pourquoi il ne va pas.
fn ecrire_champ(p: &mut ChildSpawnerCommands, c: &Champ, faire: &str) {
    p.spawn(rang()).with_children(|l| {
        let (dit, couleur) =
            if c.nom.is_empty() { ("Nom du groupement_".to_owned(), DOUX) } else { (format!("{}_", c.nom), PAPIER) };
        l.spawn((
            ChampNom,
            RelativeCursorPosition::default(),
            Node {
                flex_grow: 1.0,
                min_width: px(200),
                padding: UiRect::axes(px(8), px(3)),
                border: UiRect::all(px(1)),
                ..default()
            },
            BackgroundColor(ENCRE),
            BorderColor::all(TRAIT_CLAIR),
            children![texte(dit, 18.0, couleur)],
        ));
        bouton(l, BoutonGroupement::Valider, faire, CADRE);
        bouton(l, BoutonGroupement::Annuler, "Annuler", CADRE);
    });
    if let Some(r) = &c.refus {
        p.spawn(texte(format!("{r}."), 17.0, CUIVRE));
    }
}

/// La liste du menu. `pris` : à qui sont ceux qu'un joueur tient.
pub(super) fn liste(p: &mut ChildSpawnerCommands, lignes: &[Ligne], pris: &BTreeMap<CibleVerrou, (String, u16)>) {
    let dit = if lignes.is_empty() {
        "Aucun groupement. Choisissez des unités, puis « Former un groupement »."
    } else {
        "Un clic sur un nom choisit tout le groupement."
    };
    p.spawn(texte(dit, 17.0, DOUX));
    for x in lignes {
        if let Some(c) = &x.champ {
            ecrire_champ(p, c, "Renommer");
            continue;
        }
        p.spawn(rang()).with_children(|l| {
            let nom = format!("{} · {}", x.nom, crate::nombres::milliers(u64::from(x.effectif)));
            l.spawn(Node { flex_grow: 1.0, flex_basis: px(160), min_width: px(0), ..default() }).with_children(|n| {
                bouton(n, BoutonGroupement::Choisir(x.numero), &nom, if x.choisi { AMI_FOND } else { CADRE });
            });
            if let Some((qui, joueur)) = pris.get(&CibleVerrou::Groupement(x.numero)) {
                l.spawn(texte(qui.clone(), 17.0, crate::joueurs::couleur(*joueur)));
            }
            if x.ajouter {
                bouton(l, BoutonGroupement::Ajouter(x.numero), "Ajouter la sélection", CADRE);
            }
            bouton(l, BoutonGroupement::Voir(x.numero), "Voir", CADRE);
            bouton(l, BoutonGroupement::Nommer(But::Renommer(x.numero)), "Renommer", CADRE);
            let dit = if x.a_dissoudre { "Confirmer" } else { "Dissoudre" };
            bouton(l, BoutonGroupement::Dissoudre(x.numero), dit, if x.a_dissoudre { ACTIF } else { CADRE });
        });
    }
}

fn bouton(p: &mut ChildSpawnerCommands, action: BoutonGroupement, nom: &str, fond: Color) {
    p.spawn((
        action,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..default() },
        BackgroundColor(fond),
        BorderColor::all(TRAIT),
        children![texte(nom.to_owned(), 17.0, PAPIER)],
    ));
}

/// Le clavier va au champ tant qu'il l'a ; il le rend quand le menu du jeu s'ouvre.
pub(super) fn clavier(
    mut lues: MessageReader<KeyboardInput>,
    mut touches: ResMut<ButtonInput<KeyCode>>,
    menu: Res<super::options::Menu>,
    mut saisie: ResMut<Saisie>,
) {
    if saisie.nom.is_none() {
        lues.clear();
        return;
    }
    if menu.ouvert {
        saisie.nom = None;
        lues.clear();
        return;
    }
    for e in lues.read().filter(|e| e.state == ButtonState::Pressed) {
        let Some((_, tape)) = saisie.nom.as_mut() else { break };
        match &e.logical_key {
            Key::Escape => saisie.nom = None,
            Key::Enter => saisie.valide = true,
            k => {
                if !super::recherche::taper(tape, k, MAX_NOM_GROUPEMENT) {
                    continue;
                }
            }
        }
        touches.reset(e.key_code);
    }
}

/// Où est ce groupement : une de ses unités dont on sait la place.
fn ou_est(s: &ClientState, numero: u32) -> Option<Pos> {
    let g = s.groupements.get(numero)?;
    s.positions.iter().find(|p| g.unites.contient(p.numero)).map(|p| p.pos())
}

/// Les ordres que donne le nom tapé ; `None` : il ne va pas encore.
fn ordres(s: &ClientState, unites: &BTreeSet<u32>, but: But, nom: &str) -> Option<Vec<(Vec<u32>, Consigne)>> {
    let nom = nom.trim();
    if !nom_valide(nom) || refus(s, unites, but, nom).is_some() {
        return None;
    }
    Some(match but {
        But::Former => rejoindre(unites, nom),
        But::Renommer(groupement) => {
            vec![(Vec::new(), Consigne::Grouper(Regroupement::Renommer { groupement, nom: nom.to_owned() }))]
        }
    })
}

/// Un bouton, et ce qui dit si la souris est dessus.
type Bouton = (&'static BoutonGroupement, &'static RelativeCursorPosition, &'static mut BorderColor);

/// Le bouton sous la souris, qui ressort.
fn survole(boutons: &mut Query<Bouton>) -> Option<BoutonGroupement> {
    let mut vise = None;
    for (b, r, mut bord) in boutons {
        let dessus = r.cursor_over();
        bord.set_if_neq(BorderColor::all(if dessus { TOUCHE } else { TRAIT }));
        vise = if dessus { Some(*b) } else { vise };
    }
    vise
}

/// Clic sur un de ces boutons, ou Entrée dans le champ ; un clic ailleurs rend le clavier.
pub(super) fn cliquer(
    connection: Option<NonSend<Connection>>,
    souris: Res<ButtonInput<MouseButton>>,
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    (mut saisie, mut suivi, mut annonces): (ResMut<Saisie>, ResMut<Suivi>, MessageWriter<Annonce>),
    (mut choisir, mut viser, mut retours): (MessageWriter<Choisir>, MessageWriter<Viser>, MessageWriter<Retour>),
    mut boutons: Query<Bouton>,
    champs: Query<&RelativeCursorPosition, With<ChampNom>>,
) {
    let vise = survole(&mut boutons);
    let clic = souris.just_pressed(MouseButton::Left);
    if !clic && !saisie.valide {
        return;
    }
    if clic && vise.is_none() && champs.iter().any(|r| r.cursor_over()) {
        return;
    }
    let geste = if saisie.valide { Some(BoutonGroupement::Valider) } else { vise };
    let s = &state.0;
    let unites = groupables(s, &sel);
    let avant = std::mem::take(&mut *saisie);
    let mut envoyer = |ordres, annonces: &mut MessageWriter<Annonce>| {
        if let Some(c) = &connection {
            super::envoyer(c, ordres, None, annonces, &mut retours);
        }
    };
    match geste {
        Some(BoutonGroupement::Nommer(but)) => {
            let nom = match but {
                But::Former => String::new(),
                But::Renommer(n) => s.groupements.get(n).map(|g| g.nom.clone()).unwrap_or_default(),
            };
            saisie.nom = Some((but, nom));
        }
        Some(BoutonGroupement::Valider) => {
            let Some((but, nom)) = avant.nom else { return };
            match ordres(s, &unites, but, &nom) {
                Some(v) => envoyer(v, &mut annonces),
                // Il se corrige : ce qui ne va pas est écrit dessous.
                None => saisie.nom = Some((but, nom)),
            }
        }
        Some(BoutonGroupement::Quitter) => envoyer(quitter(&unites), &mut annonces),
        Some(BoutonGroupement::Ajouter(n)) => {
            if let Some(g) = s.groupements.get(n) {
                envoyer(rejoindre(&unites, &g.nom), &mut annonces);
            }
        }
        Some(BoutonGroupement::Choisir(n)) => {
            suivi.0 = None;
            choisir.write(Choisir { unites: s.groupements.unites(n), oublier_edifice: true });
            retours.write(Retour::Choix);
        }
        Some(BoutonGroupement::Voir(n)) => match ou_est(s, n) {
            Some(p) => {
                suivi.0 = None;
                viser.write(Viser::centre(p));
            }
            None => annonces.montrer("Pas de position : en haute mer, ou à bord d'un véhicule".to_owned()),
        },
        Some(BoutonGroupement::Dissoudre(n)) if avant.a_dissoudre == Some(n) => {
            let quoi = Consigne::Grouper(Regroupement::Dissoudre { groupement: n });
            envoyer(vec![(Vec::new(), quoi)], &mut annonces);
        }
        Some(BoutonGroupement::Dissoudre(n)) => saisie.a_dissoudre = Some(n),
        Some(BoutonGroupement::Annuler) | None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::groupements::tests::groupement;

    fn monde() -> ClientState {
        let mut s = ClientState::default();
        s.groupements.recevoir(vec![groupement(1, "Armada", [1, 2]), groupement(4, "Brest", 100..599)]);
        s
    }

    fn sel(n: impl IntoIterator<Item = u32>) -> SelectionRes {
        SelectionRes { selection: crate::selection::Selection(n.into_iter().collect()), ..default() }
    }

    #[test]
    fn le_menu_dit_ce_qu_on_peut_faire_de_chacun() {
        let s = monde();
        let vu = |n: &[u32]| {
            let v = lignes(&s, &sel(n.iter().copied()), &Saisie::default());
            v.iter().map(|x| (x.choisi, x.ajouter)).collect::<Vec<_>>()
        };
        assert_eq!(vu(&[]), [(false, false), (false, false)]);
        assert_eq!(vu(&[1, 2]), [(true, false), (false, false)], "Brest n'a plus qu'une place");
        assert_eq!(vu(&[1]), [(false, false), (false, true)]);
        assert_eq!(vu(&[7]), [(false, true), (false, true)]);
    }

    #[test]
    fn un_nom_ne_part_que_s_il_va() {
        let s = monde();
        let unites: BTreeSet<u32> = [7, 8].into();
        let part = |but, nom: &str| ordres(&s, &unites, but, nom).map(|v| v.len());
        assert_eq!(
            [part(But::Former, "  "), part(But::Former, "Nord"), part(But::Former, "Brest")],
            [None, Some(1), None]
        );
        assert_eq!([part(But::Renommer(1), "Brest"), part(But::Renommer(1), "Nord")], [None, Some(1)]);
        let saisie = Saisie { nom: Some((But::Former, "Brest".into())), ..default() };
        let refus = etat(&s, &sel([7, 8]), &saisie).champ.and_then(|c| c.refus);
        assert!(refus.is_some_and(|r| r.contains("500")));
        let saisie = Saisie { nom: Some((But::Former, String::new())), ..default() };
        assert_eq!(etat(&s, &sel([7]), &saisie).champ.and_then(|c| c.refus), None, "rien n'est encore tapé");
    }

    #[test]
    fn le_panneau_dit_le_groupement_de_la_selection() {
        let s = monde();
        let dit = |n: &[u32]| {
            let e = etat(&s, &sel(n.iter().copied()), &Saisie::default());
            (e.groupable, e.nom, e.membre)
        };
        assert_eq!(dit(&[]), (false, None, false));
        assert_eq!(dit(&[1]), (true, Some("Armada".into()), true));
        assert_eq!(dit(&[1, 7]), (true, None, true));
        assert_eq!(dit(&[7]), (true, None, false));
    }
}
