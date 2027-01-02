//! Barre d'ordres de l'affichage Commandement : état des boutons, bulle d'aide, clics.

use std::collections::BTreeSet;

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::protocol::{AeronefVue, Consigne, NavireVue, UniteVue};

use super::defilement::MARGE;
use super::gabarit::Gabarit;
use super::patrouille::{Patrouillage, Pose};
use super::saisie::{SaisieOrdre, Transbordement};
use super::{
    Affichage, BoutonOrdre, Bulle, LARGEUR_ORDRE, MINICARTE, PanneauOrdres, TexteOrdre, Toast, chargement,
    debarquer_navire, decontaminer, defilement, envoyer, formation_choisie, fret, navette, viser,
};
use crate::accostages::Accostages;
use crate::app::{SelectionRes, StateRes};
use crate::charte::*;
use crate::commandement::{self, Ordre};
use crate::options::elements::Element;
use crate::pistes::{self, Choisi};
use crate::reseau::Connection;
use crate::sons::Retour;
use crate::state::{ClientState, ConnectionStatus};
use crate::transport::ALarguer;

/// Pourquoi des hommes à bord ne suivent pas cet ordre.
const A_BORD: &str = "À bord d'un véhicule : les débarquer d'abord, ou choisir toute leur formation (E).";
/// Pourquoi des porteurs ne déchargent rien.
const VIDES: &str = "Rien à décharger : aucun des porteurs choisis n'a de cargaison.";

/// Colonnes du panneau des ordres sur un écran large : trois rangées, les commandes de tir comprises.
pub(super) const COLONNES: u8 = 7;

/// Écart entre deux boutons, et entre ce panneau et la minicarte (px).
pub(super) const ECART: f32 = 8.0;

/// Largeur du panneau des ordres (px) pour `colonnes` boutons : eux, leurs écarts, l'ascenseur, ses marges et ses filets.
pub(super) fn largeur(colonnes: u8) -> f32 {
    let n = f32::from(colonnes);
    n * LARGEUR_ORDRE + (n - 1.0) * ECART + defilement::PRISE + 32.0
}

/// Ce que le panneau des ordres laisse à sa droite sur un écran large de `ecran` px, s'il commence à `gauche` : la
/// minicarte (`minicarte` px, sa marge comprise ; 0 : cachée), si quatre colonnes tiennent à côté d'elle ; sinon la seule
/// marge, et il passe dessous.
fn a_droite(ecran: f32, gauche: f32, minicarte: f32) -> f32 {
    let laisse = minicarte + ECART;
    if minicarte > 0.0 && ecran - gauche - laisse >= largeur(4) { laisse } else { MARGE }
}

/// Range le panneau des ordres à côté de la minicarte.
pub(super) fn ranger(g: Res<Gabarit>, mut panneau: Query<&mut Node, With<PanneauOrdres>>) {
    let Ok(mut n) = panneau.single_mut() else { return };
    let (e, m) = (Element::Ordres, Element::Minicarte);
    let minicarte = if g.montre(m) { (MARGE + MINICARTE) * g.rapport(m, e) } else { 0.0 };
    let right = px(a_droite(g.ecran(e).x, g.a_cote(e), minicarte).round());
    if n.right != right {
        n.right = right;
    }
}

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
    /// Des choisies sont à bord d'un véhicule ou d'un aéronef.
    dans_les_vehicules: Vec<u32>,
    /// Celles qui sont à bord, si toute la sélection est une formation : elles font son ordre.
    a_bord: Vec<u32>,
    /// Un porteur de fret choisi a quelque chose à décharger.
    charge: bool,
    /// Aéronefs choisis, vus ou non : ils se posent, et les avions posés décollent.
    volants: Vec<Choisi<'a>>,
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
            dans_les_vehicules: s.a_bord_de_vehicules(choisis),
            a_bord: s.a_bord_en_formation(choisis),
            charge: commandement::porteurs_fret(&sel.selection, &unites, &aeronefs, c).iter().any(|n| {
                let vues = s.cargaisons.get(n);
                vues.is_some_and(|x| !x.conteneurs.is_empty() || x.lots.iter().any(|(_, q)| *q > 0.0))
            }),
            volants: pistes::choisis(s, choisis, &aeronefs),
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
            Ordre::Rejoindre | Ordre::Tenir => {
                !self.navires.is_empty() || !self.trains.is_empty() || self.lointaines || !self.a_bord.is_empty()
            }
            Ordre::Debarquer => {
                !self.navires.is_empty() || !self.trains.is_empty() || !self.dans_les_vehicules.is_empty()
            }
            Ordre::Monter => self.lointaines,
            Ordre::SePoser => !self.volants.is_empty(),
            Ordre::Decoller => !pistes::a_terre(self.volants.clone()).is_empty(),
            Ordre::Patrouiller => !self.navires.is_empty(),
            Ordre::Transborder => self.engins || self.porteur.is_some(),
            Ordre::Charger => self.cargo,
            Ordre::Embarquer => self.embarque,
            Ordre::MissionDeFeu => self.canon,
            Ordre::Securiser => self.lointaines || !self.a_bord.is_empty(),
            _ => false,
        };
        if autrement {
            return Ok(());
        }
        if self.sel.selection.0.iter().all(|n| self.dans_les_vehicules.contains(n))
            && !self.dans_les_vehicules.is_empty()
        {
            return Err(A_BORD);
        }
        if o == Ordre::Decharger && !self.charge {
            commandement::possible(o, &self.sel.selection, &self.unites, &self.aeronefs, self.s.catalogue.as_ref())?;
            return Err(VIDES);
        }
        commandement::possible(o, &self.sel.selection, &self.unites, &self.aeronefs, self.s.catalogue.as_ref())
    }

    /// Ceux à qui s'adresse l'ordre Débarquer.
    fn contenants(&self) -> Vec<u32> {
        let mut n = self.sel.selection.contenants(&self.unites, &self.aeronefs);
        n.extend(self.navires.iter().chain(&self.trains).chain(&self.dans_les_vehicules).copied());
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
    format!("{nom} : {texte}")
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
    (mut toast, mut retours): (ResMut<Toast>, MessageWriter<Retour>),
    mut patrouillage: ResMut<Patrouillage>,
    mut boutons: Query<(&BoutonOrdre, &RelativeCursorPosition, &mut BackgroundColor, &mut BorderColor)>,
    mut bulle: Query<(&mut Node, &Children), With<Bulle>>,
    mut textes: Query<&mut Text>,
    mut couleurs: Query<(&TexteOrdre, &mut TextColor)>,
    a: Res<Affichage>,
) {
    let choix = Choix::de(&state.0, &sel, &accostages);
    let mut survol = None;
    let couverte = saisie.couvre_les_ordres();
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
    commander(
        o,
        &choix,
        &accostages,
        connection.as_deref(),
        (&mut saisie, &mut patrouillage),
        (&mut toast, &mut retours),
    );
}

/// Clic sur le bouton de l'ordre `o` : il part, ou attend ce qu'il lui faut encore.
fn commander(
    o: Ordre,
    choix: &Choix,
    accostages: &Accostages,
    connection: Option<&Connection>,
    (saisie, patrouillage): (&mut SaisieOrdre, &mut Patrouillage),
    (toast, retours): (&mut Toast, &mut MessageWriter<Retour>),
) {
    let (s, sel) = (choix.s, choix.sel);
    match o {
        // Un second clic sur le bouton : chacun autour de sa piste.
        Ordre::Decoller if saisie.viser == Some(o) => {
            let Some(connection) = connection.filter(|_| s.status == ConnectionStatus::Connected) else { return };
            let avions = pistes::a_terre(choix.volants.clone());
            // Ceux qui volent déjà gardent leur ordre : à leur formation seulement s'ils sont tous à terre.
            let tous = avions.len() == sel.selection.0.len();
            let formation = if tous { formation_choisie(s, sel) } else { None };
            saisie.abandonner();
            envoyer(connection, pistes::decoller(&avions, &s.pistes, None), formation, toast, retours);
        }
        Ordre::Rejoindre
        | Ordre::Embarquer
        | Ordre::Decoller
        | Ordre::SePoser
        | Ordre::Decharger
        | Ordre::Approvisionner
        | Ordre::Securiser => viser(saisie, o, toast),
        Ordre::Decontaminer => decontaminer(saisie, toast),
        Ordre::Transborder => navette(sel, saisie, s, (choix.porteur, choix.largage), toast),
        Ordre::Charger if choix.cargo => fret::ouvrir(saisie, s, sel, toast),
        Ordre::Charger => chargement::ouvrir(saisie, toast),
        Ordre::Ravitailler => chargement::ouvrir_ravitailler(saisie, toast),
        Ordre::Patrouiller => patrouillage.commencer(toast),
        Ordre::Frapper => patrouillage.commencer_frappe(toast),
        Ordre::Larguer => patrouillage.commencer_largage(&ALarguer::de(s, sel), toast),
        Ordre::MissionDeFeu => patrouillage.commencer_feu(toast),
        Ordre::Tenir | Ordre::Debarquer | Ordre::Monter => {
            let Some(connection) = connection.filter(|_| s.status == ConnectionStatus::Connected) else { return };
            if o == Ordre::Debarquer && debarquer_navire(sel, saisie, (s, accostages), toast) {
                return;
            }
            let ordre = match o {
                Ordre::Tenir => (sel.selection.numeros(), Consigne::Tenir),
                Ordre::Monter => (sel.selection.numeros(), Consigne::Monter),
                _ => (choix.contenants(), Consigne::Debarquer),
            };
            envoyer(connection, vec![ordre], formation_choisie(s, sel), toast, retours);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::GAUCHE;
    use super::*;

    #[test]
    fn les_ordres_laissent_sa_place_a_la_minicarte() {
        let minicarte = MARGE + MINICARTE;
        for ecran in [1536.0, 1920.0, 3440.0] {
            let droite = (GAUCHE + largeur(COLONNES)).min(ecran - a_droite(ecran, GAUCHE, minicarte));
            assert!(droite <= ecran - minicarte && droite - GAUCHE >= largeur(4), "{ecran} : {droite}");
        }
        // Trop étroit pour les deux : les ordres d'abord.
        assert_eq!(a_droite(1366.0, GAUCHE, minicarte), 12.0);
        // Cachée, elle ne prend rien ; deux fois plus grande, deux fois plus.
        assert_eq!(a_droite(1920.0, GAUCHE, 0.0), 12.0);
        assert_eq!(a_droite(1920.0, GAUCHE, 2.0 * minicarte), 2.0 * minicarte + ECART);
    }
}
