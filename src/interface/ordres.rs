//! Barre d'ordres de l'affichage Commandement : état des boutons, bulle d'aide, clics.

use std::collections::BTreeSet;

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::protocol::{AeronefVue, Consigne, NavireVue, UniteVue};

use super::patrouille::{Patrouillage, Pose};
use super::saisie::{SaisieOrdre, Transbordement};
use super::{
    Affichage, BoutonOrdre, Bulle, TexteOrdre, Toast, chargement, debarquer_navire, decontaminer, envoyer,
    formation_choisie, fret, navette, viser,
};
use crate::accostages::Accostages;
use crate::app::{SelectionRes, StateRes};
use crate::charte::*;
use crate::commandement::{self, Ordre};
use crate::reseau::Connection;
use crate::state::{ClientState, ConnectionStatus};
use crate::transport::ALarguer;

/// Ce qui est choisi, vu ou non, et ce que la barre peut en faire.
struct Choix<'a> {
    s: &'a ClientState,
    sel: &'a SelectionRes,
    unites: Vec<UniteVue>,
    aeronefs: Vec<AeronefVue>,
    /// Navires choisis : ils rejoignent, tiennent, débarquent et patrouillent.
    navires: Vec<u32>,
    /// Trains choisis : de même, sans patrouiller.
    trains: Vec<u32>,
    /// Un engin de débarquement est choisi.
    engins: bool,
    /// Navire choisi qu'une navette viderait.
    porteur: Option<u32>,
    /// Un avion de transport choisi sans engin : le bouton Navette est celui du largage.
    largage: bool,
    /// Des unités sont choisies de loin, sur la carte ou le globe, ou en haute mer : elles rejoignent et tiennent.
    lointaines: bool,
    /// Un navire à cales est choisi.
    cargo: bool,
    /// Un navire, un train ou un aéronef prend à son bord celles qui sont choisies.
    embarque: bool,
    /// Un navire choisi a un canon.
    canon: bool,
}

impl<'a> Choix<'a> {
    fn de(s: &'a ClientState, sel: &'a SelectionRes, accostages: &Accostages) -> Choix<'a> {
        let c = s.catalogue.as_ref();
        let choisis: &BTreeSet<u32> = &sel.selection.0;
        let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
        let (flotte, trains) = (sel.connues.navires(&s.navires), s.trains_parmi(choisis));
        let navires: Vec<u32> = flotte.iter().map(|n| n.numero).filter(|n| choisis.contains(n)).collect();
        let engins = !commandement::navires::engins(&sel.selection, &flotte, c).is_empty();
        let porteur = commandement::navires::porteur(&sel.selection, &flotte, c);
        let transporte = aeronefs.iter().any(|a| choisis.contains(&a.numero) && commandement::largueur(c, a.genre));
        let proches = unites.iter().map(|u| u.numero).chain(aeronefs.iter().map(|a| a.numero));
        let proches = proches.chain(navires.iter().copied()).chain(trains.iter().copied());
        let lointaines = !crate::selection::lointaines(&sel.selection, proches, &s.de_loin()).is_empty();
        let vient = |n: &NavireVue| accostages.envoie_les_prendre(n.numero, &sel.selection, (&flotte, &aeronefs), c);
        let on_y_monte = || accostages.ouverts().next().is_some() || flotte.iter().any(vient);
        let a_quai = unites.iter().any(|u| choisis.contains(&u.numero)) && on_y_monte();
        Choix {
            engins,
            porteur,
            largage: !engins && porteur.is_none() && transporte,
            lointaines,
            cargo: !crate::fret::cargos(s, choisis).is_empty(),
            embarque: a_quai || crate::transport::a_portee(s, &sel.selection, &unites),
            canon: c.is_some_and(|c| !crate::soutes::canons(c, &flotte, choisis).is_empty()),
            s,
            sel,
            unites,
            aeronefs,
            navires,
            trains,
        }
    }

    /// Cet ordre leur est possible, ou pourquoi il ne l'est pas.
    fn possible(&self, o: Ordre) -> Result<(), &'static str> {
        let autrement = match o {
            Ordre::Rejoindre | Ordre::Tenir => !self.navires.is_empty() || !self.trains.is_empty() || self.lointaines,
            Ordre::Debarquer => !self.navires.is_empty() || !self.trains.is_empty(),
            Ordre::Patrouiller => !self.navires.is_empty(),
            Ordre::Transborder => self.engins || self.porteur.is_some(),
            Ordre::Charger => self.cargo,
            Ordre::Embarquer => self.embarque,
            Ordre::MissionDeFeu => self.canon,
            Ordre::Securiser => self.lointaines,
            _ => false,
        };
        if autrement {
            return Ok(());
        }
        commandement::possible(o, &self.sel.selection, &self.unites, &self.aeronefs, self.s.catalogue.as_ref())
    }

    /// Ceux à qui s'adresse l'ordre Débarquer.
    fn contenants(&self) -> Vec<u32> {
        let mut n = self.sel.selection.contenants(&self.unites, &self.aeronefs);
        n.extend(self.navires.iter().chain(&self.trains).copied());
        n.sort_unstable();
        n
    }
}

/// L'ordre `o` attend un clic dans le monde.
fn attend_un_clic(o: Ordre, saisie: &SaisieOrdre, patrouillage: &Patrouillage) -> bool {
    let pose = |p: Pose| patrouillage.actif && patrouillage.pose == p;
    let autrement = match o {
        Ordre::Decontaminer => saisie.decontaminer,
        Ordre::Charger => saisie.transvaser,
        Ordre::Transborder => saisie.transborder != Transbordement::Non || saisie.largage || pose(Pose::Navette),
        Ordre::Patrouiller => pose(Pose::Circuit),
        Ordre::Frapper => pose(Pose::Frappe),
        Ordre::Larguer => pose(Pose::Largage),
        Ordre::MissionDeFeu => pose(Pose::Feu),
        _ => false,
    };
    autrement || saisie.viser == Some(o)
}

/// Bulle d'aide d'un bouton d'ordre survolé : pourquoi il est refusé, ou comment le donner.
/// `largage` : un avion de transport choisi, dont la navette est celle du largage.
fn bulle_ordre(o: Ordre, ok: Result<(), &str>, largage: bool) -> String {
    let texte = ok.err().unwrap_or_else(|| crate::encyclopedie::aide_ordre(o, largage));
    // La navette de largage a son nom (sa barre d'ordres dit « Navette »).
    let nom = if largage && o == Ordre::Transborder { "Navette de largage" } else { o.nom() };
    format!("{nom} — {texte}")
}

/// Montre `voulu` dans la bulle, ou la cache.
fn montrer(voulu: Option<String>, (n, enfants): (&mut Mut<Node>, &Children), textes: &mut Query<&mut Text>) {
    let d = if voulu.is_some() { Display::Flex } else { Display::None };
    if n.display != d {
        n.display = d;
    }
    if let (Some(v), Some(&e)) = (voulu, enfants.first())
        && let Ok(mut t) = textes.get_mut(e)
        && t.0 != v
    {
        t.0 = v;
    }
}

/// Barre d'ordres : état des boutons, info-bulle, clics.
#[allow(clippy::too_many_arguments)]
pub(super) fn ordres(
    connection: Option<NonSend<Connection>>,
    (state, accostages): (Res<StateRes>, Res<Accostages>),
    (sel, mut saisie, tir): (Res<SelectionRes>, ResMut<SaisieOrdre>, Res<super::tir::ReglageTir>),
    souris: Res<ButtonInput<MouseButton>>,
    mut toast: ResMut<Toast>,
    mut patrouillage: ResMut<Patrouillage>,
    mut boutons: Query<(&BoutonOrdre, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor)>,
    mut bulle: Query<(&mut Node, &Children), With<Bulle>>,
    mut textes: Query<&mut Text>,
    mut couleurs: Query<(&TexteOrdre, &mut TextColor)>,
    a: Res<Affichage>,
) {
    let choix = Choix::de(&state.0, &sel, &accostages);
    let mut survol = None;
    // La liste des lots couvre la barre : ni survol ni clic au travers.
    let couverte = saisie.choisir_lot || saisie.fret.is_some();
    for (b, r, mut fond, mut bord) in &mut boutons {
        let dessus = r.cursor_over() && !couverte;
        let ok = choix.possible(b.0);
        let (f, t) = match (&ok, attend_un_clic(b.0, &saisie, &patrouillage), dessus) {
            (_, true, _) => (AMI_FOND, AMI),
            (Ok(()), _, true) => (ACTIF, PAPIER),
            (Ok(()), _, false) => (CADRE, TRAIT),
            (Err(_), _, _) => (PANNEAU, TRAIT),
        };
        if fond.0 != f {
            fond.0 = f;
        }
        bord.set_if_neq(BorderColor::all(t));
        let couleur = if ok.is_ok() { PAPIER } else { ETEINT };
        for (t, mut c) in &mut couleurs {
            if t.0 == b.0 && c.0 != couleur {
                c.0 = couleur;
            }
        }
        if dessus {
            survol = Some((b.0, ok));
        }
    }
    if let Ok((mut n, enfants)) = bulle.single_mut() {
        let voulu = survol.filter(|_| *a == Affichage::Commandement);
        let voulu = voulu.map(|(o, ok)| bulle_ordre(o, ok, choix.largage)).or_else(|| tir.bulle.map(str::to_owned));
        montrer(voulu, (&mut n, enfants), &mut textes);
    }
    if !souris.just_pressed(MouseButton::Left) {
        return;
    }
    let Some((o, Ok(()))) = survol else { return };
    commander(o, &choix, &accostages, connection.as_deref(), (&mut saisie, &mut patrouillage), &mut toast);
}

/// Clic sur le bouton de l'ordre `o` : il part, ou attend ce qu'il lui faut encore.
fn commander(
    o: Ordre,
    choix: &Choix,
    accostages: &Accostages,
    connection: Option<&Connection>,
    (saisie, patrouillage): (&mut SaisieOrdre, &mut Patrouillage),
    toast: &mut Toast,
) {
    let (s, sel) = (choix.s, choix.sel);
    match o {
        Ordre::Rejoindre | Ordre::Embarquer | Ordre::Approvisionner | Ordre::Securiser => viser(saisie, o, toast),
        Ordre::Decontaminer => decontaminer(saisie, toast),
        Ordre::Transborder => navette(sel, saisie, s, (choix.porteur, choix.largage), toast),
        Ordre::Charger if choix.cargo => fret::ouvrir(saisie, s, sel, toast),
        Ordre::Charger => chargement::ouvrir(saisie, toast),
        Ordre::Ravitailler => chargement::ouvrir_ravitailler(saisie, toast),
        Ordre::Patrouiller => patrouillage.commencer(toast),
        Ordre::Frapper => patrouillage.commencer_frappe(toast),
        Ordre::Larguer => patrouillage.commencer_largage(&ALarguer::de(s, sel), toast),
        Ordre::MissionDeFeu => patrouillage.commencer_feu(toast),
        Ordre::Tenir | Ordre::Debarquer => {
            let Some(connection) = connection.filter(|_| s.status == ConnectionStatus::Connected) else { return };
            if o == Ordre::Debarquer && debarquer_navire(sel, saisie, (s, accostages), toast) {
                return;
            }
            let ordre = match o {
                Ordre::Tenir => (sel.selection.numeros(), Consigne::Tenir),
                _ => (choix.contenants(), Consigne::Debarquer),
            };
            envoyer(connection, vec![ordre], formation_choisie(s, sel), toast);
        }
    }
}
