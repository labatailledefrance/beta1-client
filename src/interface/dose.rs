//! Le réglage d'un lot à charger (D-03), sous sa ligne dans la liste des lots ([`super::chargement`]) : un curseur, un pas
//! de moins ou de plus, et le bouton qui donne l'ordre. La logique pure est dans [`crate::dose`].

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::protocol::{Consigne, Destination};

use super::Toast;
use super::saisie::SaisieOrdre;
use crate::annonces::Annoncer;
use crate::app::SelectionRes;
use crate::charte::*;
use crate::commandement;
use crate::dose::{self, Dose};
use crate::reseau::Connection;
use crate::sons::Retour;
use crate::state::{ClientState, StateRes};

/// Hauteur de la piste et des boutons (px).
const HAUTEUR: f32 = 26.0;

/// Ce qui se clique.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub(super) enum BoutonDose {
    /// La piste du curseur, qui se tire.
    Piste,
    /// Un pas de moins, ou de plus.
    Pas(f32),
    /// Donne l'ordre, ou demande où livrer.
    Charger,
}

/// La part remplie de la piste.
#[derive(Component)]
pub(super) struct RempliDose;
/// La quantité, en mots.
#[derive(Component)]
pub(super) struct TexteDose;

/// Le réglage du lot `ressource` du dépôt `depot` pour ceux qui sont choisis ; `None` : plus de place à bord.
pub(super) fn ouvrir(s: &ClientState, sel: &SelectionRes, (depot, ressource, reste): (u32, u16, f32)) -> Option<Dose> {
    let c = s.catalogue.as_ref()?;
    let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
    let porteurs = commandement::porteurs_fret(&sel.selection, &unites, &aeronefs, Some(c));
    let au_sol = unites.iter().map(|u| {
        let t = c.unites().get(usize::from(u.genre));
        (u.numero, t.and_then(|t| t.vehicule.as_ref()).and_then(|v| v.fret))
    });
    let volent = aeronefs.iter().map(|a| (a.numero, c.aeronefs().get(usize::from(a.genre)).and_then(|t| t.fret)));
    let places = au_sol.chain(volent).filter(|x| porteurs.contains(&x.0));
    let places = places.filter_map(|(n, f)| Some(dose::place(c, &f?, s.cargaisons.get(&n), ressource)));
    let place = places.fold(0.0, f32::max);
    let unite = c.ressource(beta1_common::catalogue::IdRessource(ressource))?.unite;
    Dose::nouvelle((depot, ressource), porteurs, place.min(reste), unite)
}

/// Pose le réglage dans la liste `l` ; [`regler`] le remplit.
pub(super) fn poser(l: &mut ChildSpawnerCommands, navette: bool) {
    let cadre = Node {
        width: percent(100),
        flex_direction: FlexDirection::Column,
        row_gap: px(5),
        padding: UiRect::axes(px(8), px(6)),
        border: UiRect::all(px(1)),
        ..default()
    };
    l.spawn((cadre, BackgroundColor(PANNEAU), BorderColor::all(AMI))).with_children(|b| {
        b.spawn((TexteDose, texte("", 17.0, PAPIER)));
        b.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() }).with_children(|r| {
            bouton(r, BoutonDose::Pas(-1.0), "–");
            r.spawn((
                BoutonDose::Piste,
                RelativeCursorPosition::default(),
                Node { flex_grow: 1.0, height: px(HAUTEUR), border: UiRect::all(px(1)), ..default() },
                BackgroundColor(CADRE),
                BorderColor::all(TRAIT),
            ))
            .with_child((
                RempliDose,
                Node { width: percent(100), height: percent(100), ..default() },
                BackgroundColor(AMI),
            ));
            bouton(r, BoutonDose::Pas(1.0), "+");
            bouton(r, BoutonDose::Charger, if navette { "Où livrer" } else { "Charger" });
        });
    });
}

fn bouton(b: &mut ChildSpawnerCommands, quoi: BoutonDose, nom: &str) {
    b.spawn((
        quoi,
        RelativeCursorPosition::default(),
        Node {
            min_width: px(HAUTEUR),
            height: px(HAUTEUR),
            padding: UiRect::horizontal(px(8)),
            border: UiRect::all(px(1)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(ACTIF),
        BorderColor::all(TRAIT),
        children![texte(nom.to_owned(), 18.0, PAPIER)],
    ));
}

/// Le curseur qu'on tient, les clics, et ce que montre le réglage.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(super) fn regler(
    (state, sel, connection): (Res<StateRes>, Res<SelectionRes>, Option<NonSend<Connection>>),
    souris: Res<ButtonInput<MouseButton>>,
    (mut saisie, mut toast, mut retours): (ResMut<SaisieOrdre>, ResMut<Toast>, MessageWriter<Retour>),
    mut boutons: Query<(&BoutonDose, &RelativeCursorPosition, &mut BorderColor)>,
    mut rempli: Query<&mut Node, With<RempliDose>>,
    mut textes: Query<&mut Text, With<TexteDose>>,
    mut tenu: Local<bool>,
) {
    let s = &state.0;
    let (Some(mut d), Some(c)) = (saisie.dose.clone().filter(|_| saisie.choisir_lot), s.catalogue.as_ref()) else {
        *tenu = false;
        return;
    };
    // Le réglage est pour ceux devant qui il s'est ouvert : d'autres choisis, il se ferme.
    let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
    if commandement::porteurs_fret(&sel.selection, &unites, &aeronefs, Some(c)) != d.porteurs {
        saisie.dose = None;
        return;
    }
    let mut clic = None;
    let mut piste = None;
    for (b, r, mut bord) in &mut boutons {
        let dessus = r.cursor_over();
        bord.set_if_neq(BorderColor::all(if dessus { PAPIER } else { TRAIT }));
        if dessus && souris.just_pressed(MouseButton::Left) {
            clic = Some(*b);
        }
        if *b == BoutonDose::Piste {
            piste = r.normalized.map(|p| (p.x + 0.5).clamp(0.0, 1.0));
        }
    }
    *tenu = clic == Some(BoutonDose::Piste) || (*tenu && souris.pressed(MouseButton::Left));
    if let Some(x) = piste.filter(|_| *tenu) {
        d.placer(x);
    }
    if let Some(BoutonDose::Pas(sens)) = clic {
        d.avancer(sens);
    }
    if saisie.dose.as_ref() != Some(&d) {
        saisie.dose = Some(d.clone());
    }
    if clic == Some(BoutonDose::Charger) {
        donner(&d, &mut saisie, connection.as_deref(), (&mut *toast, &mut retours));
        return;
    }
    let large = percent(100.0 * d.place());
    for mut n in &mut rempli {
        if n.width != large {
            n.width = large;
        }
    }
    let dit = d.dite(c);
    for mut t in &mut textes {
        if t.0 != dit {
            t.0.clone_from(&dit);
        }
    }
}

/// L'ordre part ; en navette, il attend encore sa destination.
fn donner(
    d: &Dose,
    saisie: &mut SaisieOrdre,
    connection: Option<&Connection>,
    (toast, retours): (&mut impl Annoncer, &mut MessageWriter<Retour>),
) {
    (saisie.choisir_lot, saisie.dose) = (false, None);
    let (depot, ressource, quantite) = (d.depot, d.ressource, d.voulue());
    if saisie.navette {
        saisie.lot = Some((depot, ressource, quantite));
        toast.montrer("Navette : clic sur la destination (unité, dépôt ou sol)".to_owned());
    } else if let Some(connection) = connection {
        let consigne = Consigne::Charger { depot, ressource, quantite, vers: Destination::ABord, navette: false };
        super::envoyer(connection, vec![(d.porteurs.clone(), consigne)], None, toast, retours);
    }
}
