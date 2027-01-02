//! Menu **Organigramme** de la barre des affichages (D-01, F9) : toute l'armée, de l'état-major au groupe, qu'on déplie
//! échelon par échelon ; ou les formations par lieu, à terre, en mer, en l'air, puis à bord de chaque navire (G-06). Un clic
//! sur un nom choisit la formation entière, même encore à bord : l'ordre qu'elle reçoit alors, elle l'exécute une fois à terre. En tête, la sélection se détache, ou se
//! rattache à la formation qu'on désigne ensuite. L'arbre lui-même est dans [`crate::organigramme::arbre`].

use std::collections::{BTreeMap, BTreeSet};

use beta1_common::catalogue::Commandement;
use beta1_common::geo::Pos;
use beta1_common::protocol::{CibleVerrou, Consigne};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use super::barre::{Contenu, MenuBarre, MenuOuvert};
use super::renvois::mener;
use super::verrou::{self, Controle};
use super::{Suivi, Toast, groupements};
use crate::app::{Choisir, SelectionRes, Viser};
use crate::charte::*;
use crate::encyclopedie::{Rubrique, entree};
use crate::organigramme::arbre::{Cible, Grade, Ligne, Noeud, Noms, Rangee, Rangement, Vu};
use crate::reseau::Connection;
use crate::sons::Retour;
use crate::state::{ClientState, StateRes};
use crate::textes::Textes;

/// Largeur du menu, retrait d'un échelon, place du signe qui déplie et de l'ordre en cours (px).
pub(super) const LARGEUR: f32 = 660.0;
const RETRAIT: f32 = 16.0;
const SIGNE: f32 = 26.0;
const ORDRE: f32 = 150.0;
/// Le contenu se refait au plus à cette période (s) : les effectifs changent sans cesse au combat.
const PERIODE: f32 = 0.25;

/// Ce que le joueur a fait du menu.
#[derive(Resource, Default)]
pub(super) struct Arbre(Vu);

/// Ce que fait un clic dans le menu.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) enum BoutonArbre {
    /// Montrer ou cacher ses subordonnées.
    Deplier(Noeud),
    /// Ranger l'arbre ainsi.
    Ranger(Rangement),
    /// La choisir, ou y rattacher la sélection.
    Formation(u32),
    /// La caméra y va.
    Voir(u32),
    /// La sélection quitte ceux qui la commandent.
    Detacher,
    /// Le prochain clic sur une formation y rattache la sélection ; un second sur ce bouton y renonce.
    Rattacher,
}

/// La sélection, en tête du menu : son nom, et ce qu'on peut en faire.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tete {
    nom: String,
    /// Le bouton qui la détache, s'il sert : navires ou aéronefs seuls, il en fait un groupe.
    detacher: Option<&'static str>,
    /// Elle attend où se rattacher.
    rattacher: bool,
    /// Qui commande son régiment et son groupement (H-03).
    controles: Vec<Controle>,
}

/// Ce que montre le menu : la sélection, l'arbre, et à qui est chaque régiment pris, avec sa couleur.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Montre {
    tete: Option<Tete>,
    rangees: Vec<Rangee>,
    /// Les groupements tactiques, à la place de l'arbre.
    groupements: Option<Vec<groupements::Ligne>>,
    pris: BTreeMap<CibleVerrou, (String, u16)>,
}

/// Où est la formation `f` : sa première unité à terre, sinon le navire qui la porte. `None` : en haute mer, ou à bord
/// d'un véhicule.
pub(super) fn ou_est(s: &ClientState, f: u32) -> Option<Pos> {
    let unites = s.organigramme.unites(f);
    let navire = s.organigramme.formations.get(&f)?.navire;
    let a_terre = s.positions.iter().find(|p| unites.contains(&p.numero));
    a_terre.or_else(|| s.positions.iter().find(|p| Some(p.numero) == navire)).map(|p| p.pos())
}

/// Donne `consigne` à `cible`, choisie sous le nom `nom`.
fn envoyer(
    connection: &Connection,
    cible: Cible,
    consigne: Consigne,
    nom: String,
    (toast, retours): (&mut Toast, &mut MessageWriter<Retour>),
) {
    let (unites, formation) = match cible {
        // Un ordre à une formation ne nomme pas d'unités ; l'envoi veut savoir qu'il y en a.
        Cible::Formation(f) => (vec![f], Some((f, nom))),
        Cible::Unites(v) => (v, None),
    };
    super::envoyer(connection, vec![(unites, consigne)], formation, toast, retours);
}

/// Clic dans le menu : déplier, choisir, aller voir, détacher, rattacher.
pub(super) fn cliquer(
    connection: Option<NonSend<Connection>>,
    (souris, ouvert): (Res<ButtonInput<MouseButton>>, Res<MenuOuvert>),
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    (mut arbre, mut suivi, mut toast): (ResMut<Arbre>, ResMut<Suivi>, ResMut<Toast>),
    (mut choisir, mut viser, mut retours): (MessageWriter<Choisir>, MessageWriter<Viser>, MessageWriter<Retour>),
    mut boutons: Query<(&BoutonArbre, &RelativeCursorPosition, &mut BorderColor)>,
) {
    if ouvert.0 != Some(MenuBarre::Organigramme) {
        return;
    }
    let mut clic = None;
    for (b, r, mut bord) in &mut boutons {
        let dessus = r.cursor_over();
        bord.set_if_neq(BorderColor::all(if dessus { TOUCHE } else { TRAIT }));
        if dessus && souris.just_pressed(MouseButton::Left) {
            clic = Some(*b);
        }
    }
    let s = &state.0;
    let (o, choisies) = (&s.organigramme, &sel.selection.0);
    let nom = || nom_de_la_selection(s, &sel).unwrap_or_default();
    match clic {
        Some(BoutonArbre::Deplier(n)) => {
            if !arbre.0.deplies.remove(&n) {
                arbre.0.deplies.insert(n);
            }
        }
        Some(BoutonArbre::Ranger(r)) => arbre.0.rangement = r,
        Some(BoutonArbre::Formation(f)) if arbre.0.rattacher => {
            arbre.0.rattacher = false;
            match (o.rattachement(&s.choix(choisies), f), &connection) {
                (Some(c), Some(vers)) => {
                    envoyer(vers, c, Consigne::Rattacher { formation: f }, nom(), (&mut toast, &mut retours));
                    arbre.0.deplies.insert(Noeud::Formation(f));
                }
                (None, _) => toast.montrer("Cette formation ne peut pas prendre la sélection".to_owned()),
                (_, None) => {}
            }
        }
        Some(BoutonArbre::Formation(f)) => {
            suivi.0 = None;
            choisir.write(Choisir { unites: o.unites(f), oublier_edifice: true });
            retours.write(Retour::Choix);
        }
        Some(BoutonArbre::Voir(f)) => match ou_est(s, f) {
            Some(p) => {
                suivi.0 = None;
                viser.write(Viser::centre(p));
            }
            None => toast.montrer("Pas de position : en haute mer, ou à bord d'un véhicule".to_owned()),
        },
        Some(BoutonArbre::Detacher) => {
            if let (Some(c), Some(vers)) = (o.detachement(&s.choix(choisies)), &connection) {
                envoyer(vers, c, Consigne::Detacher, nom(), (&mut toast, &mut retours));
            }
        }
        Some(BoutonArbre::Rattacher) => arbre.0.rattacher = !arbre.0.rattacher,
        None => {}
    }
}

/// Nom de ce qui est choisi, parmi ce que l'organigramme commande : une formation, ou un nombre d'unités, de navires et
/// d'aéronefs encore seuls.
fn nom_de_la_selection(s: &ClientState, sel: &SelectionRes) -> Option<String> {
    if let Some((_, nom)) = super::formation_choisie(s, sel) {
        return Some(nom);
    }
    let choix = s.choix(&sel.selection.0);
    let rangs = choix.tous.iter().filter(|u| s.organigramme.formation_de(**u).is_some()).count();
    let mut dit = Vec::new();
    // Ceux d'une formation y sont déjà comptés.
    let seuls = |v: &BTreeSet<u32>| v.iter().filter(|n| s.organigramme.formation_de(**n).is_none()).count();
    let quoi = [(rangs, "unité"), (seuls(&choix.navires), "navire"), (seuls(&choix.aeronefs), "aéronef")];
    for (n, nom) in quoi.into_iter().filter(|x| x.0 > 0) {
        dit.push(format!("{n} {nom}{}", if n > 1 { "s" } else { "" }));
    }
    (!dit.is_empty()).then(|| dit.join(", "))
}

/// Nom d'un commandement et son sigle : « 9e brigade d'infanterie de marine (9e BIMa) ».
pub(super) fn nom_du_commandement(textes: &Textes, c: &Commandement) -> String {
    let nom = textes.texte(&format!("commandement-{}", c.id));
    format!("{nom} ({})", textes.texte(&format!("commandement-{}-sigle", c.id)))
}

/// Ce que doit montrer le menu.
fn modele(s: &ClientState, sel: &SelectionRes, vu: &Vu, saisie: &groupements::Saisie) -> Montre {
    let (o, choisies) = (&s.organigramme, &sel.selection.0);
    let textes = s.textes.clone().unwrap_or_default();
    let choix = s.choix(choisies);
    let formation = |f: u32, complet: bool| s.nom_de_formation(&textes, f, complet);
    let navire = |n: u32| s.nom_de(&textes, n).unwrap_or_else(|| "un navire".to_owned());
    let tete = nom_de_la_selection(s, sel).map(|nom| Tete {
        nom,
        detacher: o.detachement(&choix).map(|_| if o.sans_formation(&choix) { "Grouper" } else { "Détacher" }),
        rattacher: vu.rattacher,
        controles: verrou::controles(s, sel),
    });
    let commandement = |c: &Commandement| nom_du_commandement(&textes, c);
    let noms = Noms { formation: &formation, navire: &navire, commandement: &commandement };
    let groupements = (vu.rangement == Rangement::ParGroupement).then(|| groupements::lignes(s, sel, saisie));
    let rangees = if groupements.is_some() { Vec::new() } else { o.rangees(vu, &choix, s.catalogue.as_ref(), &noms) };
    Montre { tete, rangees, groupements, pris: verrou::pris(s) }
}

/// Ce que l'arbre déplie à l'ouverture du menu : l'état-major, et jusqu'à la sélection.
fn deplier(s: &ClientState, sel: &SelectionRes) -> Vec<Noeud> {
    let c = s.catalogue.as_ref();
    let tous = (0..).zip(c.map_or(&[][..], |c| c.commandements()));
    let mut v: Vec<Noeud> = tous.filter(|(_, x)| x.parent.is_none()).map(|(k, _)| Noeud::Commandement(k)).collect();
    if let Some(f) = s.organigramme.commune(&sel.selection.0) {
        v.extend(s.organigramme.au_dessus(f, c));
    }
    v
}

/// Refait le contenu quand il change, menu ouvert seulement. À l'ouverture, l'arbre se déplie jusqu'à la sélection.
pub(super) fn montrer(
    mut commands: Commands,
    (ouvert, temps): (Res<MenuOuvert>, Res<Time>),
    (state, sel): (Res<StateRes>, Res<SelectionRes>),
    (mut arbre, saisie): (ResMut<Arbre>, Res<groupements::Saisie>),
    contenus: Query<(Entity, &Contenu)>,
    mut fait: Local<Option<(f32, Montre)>>,
) {
    if ouvert.0 != Some(MenuBarre::Organigramme) {
        if fait.take().is_some() {
            arbre.0.rattacher = false;
        }
        return;
    }
    let maintenant = temps.elapsed_secs();
    if fait.as_ref().is_some_and(|(t, _)| maintenant - t < PERIODE) && !arbre.is_changed() && !saisie.is_changed() {
        return;
    }
    let s = &state.0;
    if fait.is_none() {
        arbre.0.deplies.extend(deplier(s, &sel));
    }
    let voulu = modele(s, &sel, &arbre.0, &saisie);
    if fait.as_ref().is_none_or(|(_, m)| *m != voulu) {
        let Some((e, _)) = contenus.iter().find(|(_, c)| c.0 == MenuBarre::Organigramme) else { return };
        commands.entity(e).despawn_children().with_children(|p| {
            tete(p, voulu.tete.as_ref());
            rangements(p, arbre.0.rangement);
            if let Some(g) = &voulu.groupements {
                groupements::liste(p, g, &voulu.pris);
            }
            for r in &voulu.rangees {
                rangee(p, r, arbre.0.rattacher, &voulu.pris);
            }
        });
    }
    *fait = Some((maintenant, voulu));
}

/// La sélection et ses deux ordres, ou à quoi sert le menu.
fn tete(p: &mut ChildSpawnerCommands, t: Option<&Tete>) {
    let Some(t) = t else {
        p.spawn(texte("Un clic sur un nom choisit la formation.", 17.0, DOUX));
        return;
    };
    p.spawn(Node { column_gap: px(8), align_items: AlignItems::Center, ..default() }).with_children(|l| {
        l.spawn(Node { flex_grow: 1.0, flex_basis: px(0), ..default() }).with_child(texte(t.nom.clone(), 19.0, AMI));
        if let Some(nom) = t.detacher {
            bouton(l, BoutonArbre::Detacher, nom, 17.0, (Node::default(), CADRE, PAPIER));
        }
        let nom = if t.rattacher { "Annuler" } else { "Rattacher à…" };
        bouton(l, BoutonArbre::Rattacher, nom, 17.0, (Node::default(), CADRE, PAPIER));
    });
    t.controles.iter().for_each(|c| verrou::ligne(p, c));
    if t.rattacher {
        p.spawn(texte("Choisir où la rattacher : un clic sur une formation marquée « ici ».", 17.0, PAPIER));
    }
}

/// Les façons de ranger l'arbre, et les groupements tactiques ; celle en vigueur ressort.
fn rangements(p: &mut ChildSpawnerCommands, actuel: Rangement) {
    p.spawn(Node { column_gap: px(8), ..default() }).with_children(|l| {
        let choix = [
            (Rangement::ParCommandement, "Par commandement"),
            (Rangement::ParLieu, "Par lieu"),
            (Rangement::ParGroupement, "Groupements tactiques"),
        ];
        for (r, nom) in choix {
            let fond = if r == actuel { AMI_FOND } else { CADRE };
            bouton(l, BoutonArbre::Ranger(r), nom, 17.0, (Node::default(), fond, PAPIER));
        }
    });
}

/// Le signe qui déplie ce nœud, ou le replie.
fn signe(n: &mut ChildSpawnerCommands, noeud: Noeud, depliee: bool) {
    let place = Node { width: px(SIGNE), flex_shrink: 0.0, justify_content: JustifyContent::Center, ..default() };
    bouton(n, BoutonArbre::Deplier(noeud), if depliee { "–" } else { "+" }, 17.0, (place, CADRE, PAPIER));
}

/// Place d'une rangée à cette profondeur dans l'arbre.
fn retrait(profondeur: u8) -> Node {
    let padding = UiRect::left(px(RETRAIT * f32::from(profondeur)));
    Node { padding, column_gap: px(6), align_items: AlignItems::Center, ..default() }
}

/// Place d'un nom : ce qui reste de la rangée.
fn place_du_nom() -> Node {
    Node { flex_grow: 1.0, flex_basis: px(0), min_width: px(0), ..default() }
}

/// Un commandement : il se déplie, il ne se choisit pas.
fn grade(p: &mut ChildSpawnerCommands, g: &Grade) {
    let noeud = Noeud::Commandement(g.commandement);
    p.spawn(retrait(g.profondeur)).with_children(|n| {
        signe(n, noeud, g.depliee);
        let nom = format!("{} · {}", g.nom, crate::nombres::milliers(u64::from(g.effectif)));
        bouton(n, BoutonArbre::Deplier(noeud), &nom, 18.0, (place_du_nom(), Color::NONE, AMI));
    });
}

/// Un lieu, un commandement, ou une formation et ses boutons. `rattacher` : on cherche où rattacher la sélection ; `pris` :
/// à qui sont les régiments pris, dit à la place de leur ordre.
fn rangee(p: &mut ChildSpawnerCommands, r: &Rangee, rattacher: bool, pris: &BTreeMap<CibleVerrou, (String, u16)>) {
    let l = match r {
        Rangee::Lieu(lieu) => {
            p.spawn(titre(lieu, 19.0));
            return;
        }
        Rangee::Commandement(g) => return grade(p, g),
        Rangee::Formation(l) => l,
    };
    let mut e = p.spawn(retrait(l.profondeur));
    mener(&mut e, l.modele.map(|m| entree(Rubrique::Formations, m)));
    e.with_children(|n| {
        match l.depliee {
            Some(d) => signe(n, Noeud::Formation(l.formation), d),
            None => {
                n.spawn(Node { width: px(SIGNE), flex_shrink: 0.0, ..default() });
            }
        }
        let (fond, couleur) = allure(l, rattacher);
        let a_bord = if l.a_bord.is_empty() { String::new() } else { format!(" · à bord : {}", l.a_bord) };
        let nom = format!("{} · {}{a_bord}", l.nom, crate::nombres::milliers(u64::from(l.effectif)));
        bouton(n, BoutonArbre::Formation(l.formation), &nom, 18.0, (place_du_nom(), fond, couleur));
        let (dit, couleur) = match pris.get(&CibleVerrou::Regiment(l.formation)) {
            _ if l.accueille => ("ici", AMI),
            Some((qui, joueur)) => (qui.as_str(), crate::joueurs::couleur(*joueur)),
            None => (l.ordre, DOUX),
        };
        let place = Node { width: px(ORDRE), flex_shrink: 0.0, ..default() };
        n.spawn(place).with_child(texte(dit.to_owned(), 17.0, couleur));
        bouton(n, BoutonArbre::Voir(l.formation), "Voir", 17.0, (Node::default(), CADRE, PAPIER));
    });
}

/// Fond et texte d'un nom : la formation choisie ressort ; quand on rattache, celles qui ne peuvent pas prendre la
/// sélection s'effacent.
fn allure(l: &Ligne, rattacher: bool) -> (Color, Color) {
    let fond = if l.choisie { AMI_FOND } else { CADRE };
    (fond, if rattacher && !l.accueille { ETEINT } else { PAPIER })
}

/// Un bouton du menu, à sa place, sur son fond, de cette couleur.
fn bouton(
    p: &mut ChildSpawnerCommands,
    action: BoutonArbre,
    nom: &str,
    taille: f32,
    (place, fond, couleur): (Node, Color, Color),
) {
    p.spawn((
        action,
        RelativeCursorPosition::default(),
        Node { padding: UiRect::axes(px(8), px(2)), border: UiRect::all(px(1)), ..place },
        BackgroundColor(fond),
        BorderColor::all(TRAIT),
        children![texte(nom.to_owned(), taille, couleur)],
    ));
}

#[cfg(test)]
mod tests {
    use beta1_common::catalogue::Echelon;
    use beta1_common::protocol::{FormationVue, Plages, PositionVue, Sorte};

    use super::*;
    use crate::commandement::tests::BREST;

    fn formation(numero: u32, navire: Option<u32>, membres: (u32, u32)) -> FormationVue {
        FormationVue {
            numero,
            modele: None,
            echelon: Echelon::Groupe,
            parent: None,
            ordinal: 0,
            regiment: None,
            membres: Plages(vec![membres]),
            consigne: 0,
            but: None,
            propre: false,
            dissoute: false,
            navire,
        }
    }

    #[test]
    fn la_camera_va_a_la_formation_ou_a_son_navire() {
        let mut s = ClientState::default();
        s.organigramme.recevoir(vec![formation(0, None, (10, 12)), formation(1, Some(90), (20, 22))]);
        assert_eq!(ou_est(&s, 0), None);
        let la = |n, sorte, x| PositionVue::new(n, 0, sorte, BREST.offset([x, 0.0]));
        s.positions = vec![la(11, Sorte::Unite, 0.0), la(90, Sorte::Navire, 300.0)];
        assert!(ou_est(&s, 0).unwrap().distance(BREST) < 5.0);
        assert!(ou_est(&s, 1).unwrap().distance(BREST.offset([300.0, 0.0])) < 5.0);
        // Un de ses hommes à terre : c'est lui qu'on va voir.
        s.positions.push(la(20, Sorte::Unite, 900.0));
        assert!(ou_est(&s, 1).unwrap().distance(BREST.offset([900.0, 0.0])) < 5.0);
        assert_eq!(ou_est(&s, 7), None);
    }

    #[test]
    fn un_groupe_ad_hoc_dit_de_quoi_il_est() {
        let mut s = ClientState { catalogue: Some(crate::state::tests::catalogue_artillerie()), ..default() };
        let numerote = FormationVue { ordinal: 2, ..formation(1, None, (20, 22)) };
        s.organigramme.recevoir(vec![formation(0, None, (10, 11)), numerote, formation(3, None, (30, 31))]);
        s.positions = [10, 20].map(|n| PositionVue::new(n, 0, Sorte::Unite, BREST)).to_vec();
        let t = crate::textes::Textes::default();
        let piece = t.nom_unite(s.catalogue.as_ref().unwrap(), 0);
        assert_eq!(s.nom_de_formation(&t, 0, false), format!("Groupe 0 · {piece}"));
        assert_eq!(s.nom_de_formation(&t, 1, false), "2e groupe");
        // Son premier membre n'est pas connu : son numéro seul.
        assert_eq!(s.nom_de_formation(&t, 3, false), "Groupe 3");
    }

    #[test]
    fn la_tete_dit_ce_qui_est_choisi() {
        let mut s = ClientState::default();
        s.organigramme.recevoir(vec![formation(0, None, (10, 13)), formation(1, None, (20, 22))]);
        let sel = |n: &[u32]| {
            let selection = crate::selection::Selection(n.iter().copied().collect());
            SelectionRes { selection, ..default() }
        };
        let la = |n, sorte| PositionVue::new(n, 0, sorte, BREST);
        s.positions = vec![la(90, Sorte::Navire), la(91, Sorte::Navire), la(95, Sorte::Aeronef), la(99, Sorte::Train)];
        let tete = |n: &[u32]| {
            modele(&s, &sel(n), &Vu::default(), &groupements::Saisie::default()).tete.map(|t| (t.nom, t.detacher))
        };
        let dit = |nom: &str, detacher| Some((nom.to_owned(), detacher));
        assert_eq!(tete(&[]), None);
        // Un train : hors de l'organigramme.
        assert_eq!(tete(&[99]), None);
        assert_eq!(tete(&[10, 11, 12]), dit("Groupe 0", None));
        assert_eq!(tete(&[10, 20, 99]), dit("2 unités", Some("Détacher")));
        // Des navires encore seuls : on peut en faire un groupe naval.
        assert_eq!(tete(&[90]), dit("1 navire", None));
        assert_eq!(tete(&[90, 91]), dit("2 navires", Some("Grouper")));
        assert_eq!(tete(&[10, 90, 95]), dit("1 unité, 1 navire, 1 aéronef", Some("Détacher")));
    }
}
