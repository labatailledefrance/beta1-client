//! Consigne de tir des unités choisies (D-02), à la suite des ordres de la barre : feu libre, riposte ou cessez-le-feu, et la portée
//! au plus, réglée d'un curseur. Ce n'est pas un ordre : elles continuent ce qu'elles font.
//!
//! Pendant le réglage, un cercle au sol montre jusqu'où elles tireront. Dans le monde, un rond au-dessus de celles qui
//! ripostent seulement, barré au-dessus de celles qui ne tirent pas : la forme les distingue, pas la couleur (C-08).

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use beta1_common::catalogue::{ArmeDeBord, Catalogue};
use beta1_common::geo::Pos;
use beta1_common::protocol::{Consigne, ConsigneTir, ModeTir, PORTEE_CONTACT, PORTEES_TIR, Sorte};

use super::saisie::SaisieOrdre;
use super::{Affichage, Toast, envoyer, formation_choisie};
use crate::app::{CameraPrincipale, GlobeRes, SelectionRes, StateRes, VueRes, sol};
use crate::charte::*;
use crate::reseau::Connection;
use crate::state::{ClientState, ConnectionStatus};
use crate::terrain::Terrain;

/// Place du curseur (de 0 à 1) à partir de laquelle il ne limite plus rien.
const AU_BOUT: f32 = 0.97;
/// Temps (s) où le curseur garde ce qu'on vient de régler, avant que le serveur ne le redise.
const ATTENTE: f32 = 1.0;
/// Cercles de portée au plus : au-delà, un seul, autour du milieu des unités choisies.
const CERCLES: usize = 8;
/// Au-delà de cette distance de l'œil (m), pas de rond au-dessus des unités.
const PORTEE_RONDS: f32 = 1_500.0;
/// Ronds au plus à l'écran, et leur écart au moins (pixels) : un groupe serré n'en a qu'un.
const RONDS: usize = 128;
const ECART_RONDS: f32 = 26.0;

/// Ce qui se clique.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum BoutonTir {
    Mode(ModeTir),
    /// La piste du curseur.
    Piste,
    /// Rend à chaque arme sa portée.
    Auto,
}

/// La part remplie de la piste.
#[derive(Component)]
pub(super) struct Rempli;
/// La portée réglée, en mots.
#[derive(Component)]
pub(super) struct TextePortee;

/// Largeur de la portée en mots, et du bouton « Auto » (px).
const PORTEE: f32 = 82.0;
const AUTO: f32 = 54.0;

/// Réglage en cours.
#[derive(Resource, Default)]
pub(super) struct ReglageTir {
    /// Portée sous le curseur, tant qu'on le tient.
    tenu: Option<Option<u16>>,
    /// Ce qui vient de partir, et jusqu'à quand on le montre (s).
    parti: Option<(Option<u16>, f32)>,
    /// La souris est sur la portée : ses cercles se montrent.
    survol: bool,
    /// Aide de ce qui est survolé, pour la bulle de la barre d'ordres.
    pub(super) bulle: Option<&'static str>,
}

/// Nom d'un mode, sur son bouton et dans la confirmation.
pub(super) fn nom(m: ModeTir) -> &'static str {
    match m {
        ModeTir::Libre => "Feu libre",
        ModeTir::Riposte => "Riposte",
        ModeTir::CessezLeFeu => "Cessez-le-feu",
    }
}

fn aide(b: BoutonTir) -> &'static str {
    match b {
        BoutonTir::Mode(ModeTir::Libre) => {
            "Feu libre — les unités choisies tirent d'elles-mêmes sur les zombies à portée ; sur ceux qui errent, de près seulement."
        }
        BoutonTir::Mode(ModeTir::Riposte) => {
            "Riposte — elles ne tirent que sur les zombies qui chargent, et laissent passer ceux qui errent."
        }
        BoutonTir::Mode(ModeTir::CessezLeFeu) => {
            "Cessez-le-feu — elles ne tirent plus, sauf au contact, à 15 m. Une alerte prévient si elles sont attaquées. Les missions de feu et les frappes ordonnées partent quand même."
        }
        BoutonTir::Piste => {
            "Portée au plus — glisser pour choisir jusqu'où elles tirent ; tout à droite, chaque arme tire à sa portée."
        }
        BoutonTir::Auto => "Portée automatique — chaque arme tire jusqu'à sa propre portée.",
    }
}

/// Mot du bouton d'un mode : court, il n'a que le tiers de deux cases d'ordre.
fn mot(m: ModeTir) -> &'static str {
    match m {
        ModeTir::Libre => "Libre",
        ModeTir::Riposte => "Riposte",
        ModeTir::CessezLeFeu => "Cessez",
    }
}

/// Pose les commandes de tir dans la grille des ordres, sur `large` px et la hauteur d'un bouton : les modes, puis la
/// portée, son curseur et « Auto ».
pub(super) fn poser(g: &mut ChildSpawnerCommands, large: f32) {
    let ligne = || Node { column_gap: px(6), align_items: AlignItems::Center, ..default() };
    let bouton = |b: BoutonTir, width: f32, mot: &'static str| {
        (
            b,
            RelativeCursorPosition::default(),
            Node {
                width: px(width),
                height: px(27),
                border: UiRect::all(px(1)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(CADRE),
            BorderColor::all(TRAIT),
            children![texte(mot, 17.0, PAPIER)],
        )
    };
    let colonne = Node { width: px(large), flex_direction: FlexDirection::Column, row_gap: px(6), ..default() };
    g.spawn(colonne).with_children(|c| {
        c.spawn(ligne()).with_children(|l| {
            for m in ModeTir::TOUS {
                l.spawn(bouton(BoutonTir::Mode(m), (large - 12.0) / 3.0, mot(m)));
            }
        });
        c.spawn(ligne()).with_children(|l| {
            l.spawn((Node { width: px(PORTEE), ..default() }, children![(TextePortee, texte("", 17.0, PAPIER))]));
            l.spawn((
                BoutonTir::Piste,
                RelativeCursorPosition::default(),
                Node {
                    width: px(large - PORTEE - AUTO - 12.0),
                    height: px(27),
                    border: UiRect::all(px(1)),
                    ..default()
                },
                BackgroundColor(PANNEAU),
                BorderColor::all(TRAIT),
            ))
            .with_child((
                Rempli,
                Node { width: percent(100), height: percent(100), ..default() },
                BackgroundColor(ACTIF),
            ));
            l.spawn(bouton(BoutonTir::Auto, AUTO, "Auto"));
        });
    });
}

/// Les armes d'un type, à tir direct : la plus longue portée (m).
fn plus_longue(c: &Catalogue, armes: impl Iterator<Item = beta1_common::catalogue::IdArme>) -> f32 {
    let directes = armes.filter_map(|a| c.armes().get(usize::from(a.0))).filter(|a| a.indirect.is_none() && !a.lance());
    directes.map(|a| a.portee).fold(0.0, f32::max)
}

/// Ceux qui sont choisis et armés, en vue ou au loin : où ils sont, s'ils ont une place sur la carte, et la plus longue
/// portée de leurs armes (m).
fn tireurs(s: &ClientState, sel: &SelectionRes) -> BTreeMap<u32, (Option<Pos>, f32)> {
    let Some(c) = &s.catalogue else { return BTreeMap::new() };
    let portee = |sorte: Sorte, genre: u16| {
        let k = usize::from(genre);
        let bord = |armes: &[ArmeDeBord]| plus_longue(c, armes.iter().map(|x| x.dotation.arme));
        match sorte {
            Sorte::Unite => c
                .unites()
                .get(k)
                .map_or(0.0, |t| plus_longue(c, t.armes.iter().filter(|d| !d.a_passer).map(|d| d.arme))),
            Sorte::Aeronef => c.aeronefs().get(k).map_or(0.0, |t| bord(&t.armes)),
            Sorte::Navire => c.navires().get(k).map_or(0.0, |t| bord(&t.armes)),
            Sorte::Train => 0.0,
        }
    };
    // Le mieux connu en dernier : il remplace les autres.
    let large = s.haute_mer.au_large().map(|t| (t.numero, None, Sorte::Navire, t.genre));
    let loin = s.positions.iter().map(|p| (p.numero, Some(p.pos()), p.sorte, p.genre));
    let unites = sel.connues.unites(&s.unites).into_iter().map(|u| (u.numero, Some(u.pos), Sorte::Unite, u.genre));
    let vols = sel.connues.aeronefs(&s.aeronefs).into_iter().map(|a| (a.numero, Some(a.pos), Sorte::Aeronef, a.genre));
    let navires = sel.connues.navires(&s.navires).into_iter().map(|n| (n.numero, Some(n.pos), Sorte::Navire, n.genre));
    let tous = large.chain(loin).chain(unites).chain(vols).chain(navires);
    let choisis = tous.filter(|x| sel.selection.0.contains(&x.0));
    choisis.map(|(n, pos, sorte, genre)| (n, (pos, portee(sorte, genre)))).filter(|(_, x)| x.1 > 0.0).collect()
}

/// Ce qu'ont en commun les consignes de ces unités.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Commune {
    /// `None` : elles n'ont pas le même.
    mode: Option<ModeTir>,
    /// `None` : elles n'ont pas la même.
    portee: Option<Option<u16>>,
}

fn commune(consignes: impl Iterator<Item = ConsigneTir>) -> Commune {
    let mut c = Commune::default();
    for (k, x) in consignes.enumerate() {
        c.mode = if k == 0 { Some(x.mode) } else { c.mode.filter(|m| *m == x.mode) };
        c.portee = if k == 0 { Some(x.portee) } else { c.portee.filter(|p| *p == x.portee) };
    }
    c
}

/// Portée réglée par le curseur à la place `x` (de 0 à 1), quand la plus longue est de `max` m : à chaque pas, la même part
/// de plus ; en mètres ronds.
fn portee_en(x: f32, max: f32) -> Option<u16> {
    if x >= AU_BOUT {
        return None;
    }
    let min = f32::from(PORTEE_CONTACT);
    let m = min * (max.max(min) / min).powf(x.max(0.0) / AU_BOUT);
    let pas = match m {
        m if m < 100.0 => 5.0,
        m if m < 500.0 => 10.0,
        _ => 50.0,
    };
    Some(((m / pas).round() * pas) as u16).map(|m| m.clamp(*PORTEES_TIR.start(), *PORTEES_TIR.end()))
}

/// L'inverse : la place du curseur pour cette portée.
fn place_de(portee: Option<u16>, max: f32) -> f32 {
    let min = f32::from(PORTEE_CONTACT);
    let Some(p) = portee.map(f32::from).filter(|p| *p < max) else { return 1.0 };
    if max <= min { 1.0 } else { ((p / min).ln() / (max / min).ln() * AU_BOUT).clamp(0.0, 1.0) }
}

/// Les ordres qui règlent ces unités : `changer` ce qui change de la consigne de chacune, le reste leur demeure.
fn reglages(
    s: &ClientState,
    unites: impl Iterator<Item = u32>,
    changer: impl Fn(&mut ConsigneTir),
) -> Vec<(Vec<u32>, Consigne)> {
    let mut par_consigne: BTreeMap<ConsigneTir, Vec<u32>> = BTreeMap::new();
    for n in unites {
        let mut c = s.consigne_tir(n);
        changer(&mut c);
        par_consigne.entry(c).or_default().push(n);
    }
    par_consigne.into_iter().map(|(c, n)| (n, Consigne::Tirer(c))).collect()
}

/// Les nœuds des commandes de tir.
#[derive(SystemParam)]
pub(super) struct Noeuds<'w, 's> {
    boutons: Query<
        'w,
        's,
        (&'static BoutonTir, &'static RelativeCursorPosition, &'static mut BackgroundColor, &'static mut BorderColor),
    >,
    rempli: Query<'w, 's, &'static mut Node, With<Rempli>>,
    texte: Query<'w, 's, &'static mut Text, With<TextePortee>>,
}

impl Noeuds<'_, '_> {
    /// Ce qui est sous la souris, et où sur sa largeur (de 0 à 1).
    fn survole(&self) -> Option<(BoutonTir, f32)> {
        let (b, r, ..) = self.boutons.iter().find(|(_, r, ..)| r.cursor_over())?;
        Some((*b, r.normalized?.x + 0.5))
    }

    /// Où est la souris sur la largeur de la piste, même sortie de là.
    fn sur_la_piste(&self) -> Option<f32> {
        let (_, r, ..) = self.boutons.iter().find(|(b, ..)| **b == BoutonTir::Piste)?;
        Some((r.normalized?.x + 0.5).clamp(0.0, 1.0))
    }

    /// Montre la consigne `c` ; `max` : la plus longue portée des unités choisies (m), 0 si aucune n'est armée.
    fn montrer(&mut self, c: Commune, max: f32, survol: Option<BoutonTir>) {
        for (b, _, mut fond, mut bord) in &mut self.boutons {
            let en_vigueur = match b {
                BoutonTir::Mode(m) => c.mode == Some(*m),
                BoutonTir::Auto => c.portee == Some(None),
                BoutonTir::Piste => false,
            } && max > 0.0;
            let dessus = survol == Some(*b) && max > 0.0;
            let (f, t) = match (en_vigueur, dessus) {
                (true, _) => (AMI_FOND, AMI),
                (_, true) if *b != BoutonTir::Piste => (ACTIF, PAPIER),
                (_, true) => (PANNEAU, PAPIER),
                _ => (if *b == BoutonTir::Piste || max <= 0.0 { PANNEAU } else { CADRE }, TRAIT),
            };
            fond.set_if_neq(BackgroundColor(f));
            bord.set_if_neq(BorderColor::all(t));
        }
        let large = percent(100.0 * if max > 0.0 { c.portee.map_or(0.0, |p| place_de(p, max)) } else { 0.0 });
        for mut n in &mut self.rempli {
            if n.width != large {
                n.width = large;
            }
        }
        let dit = match c.portee {
            _ if max <= 0.0 => "sans arme".to_owned(),
            None => "diverses".to_owned(),
            Some(None) => format!("{max:.0} m"),
            Some(Some(p)) => format!("{p} m"),
        };
        for mut t in &mut self.texte {
            if t.0 != dit {
                t.0.clone_from(&dit);
            }
        }
    }
}

/// Commandes de tir : leur état, le curseur qu'on tient, les clics.
#[allow(clippy::too_many_arguments)]
pub(super) fn regler(
    connection: Option<NonSend<Connection>>,
    (state, sel, saisie): (Res<StateRes>, Res<SelectionRes>, Res<SaisieOrdre>),
    (a, temps): (Res<Affichage>, Res<Time<Real>>),
    souris: Res<ButtonInput<MouseButton>>,
    mut reglage: ResMut<ReglageTir>,
    mut toast: ResMut<Toast>,
    mut noeuds: Noeuds,
) {
    let r = &mut *reglage;
    (r.survol, r.bulle) = (false, None);
    if *a != Affichage::Commandement || sel.selection.0.is_empty() {
        (r.tenu, r.parti) = (None, None);
        return;
    }
    let s = &state.0;
    let armes = tireurs(s, &sel);
    let max = armes.values().map(|x| x.1).fold(0.0, f32::max);
    // La liste des lots couvre la barre : ni survol ni clic au travers.
    let survol = noeuds.survole().filter(|_| !(saisie.choisir_lot || saisie.fret.is_some()));
    r.bulle = survol.map(|(b, _)| aide(b));
    let clic = survol.filter(|_| souris.just_pressed(MouseButton::Left) && max > 0.0).map(|(b, _)| b);
    if clic == Some(BoutonTir::Piste) {
        r.tenu = Some(None);
    }
    if r.tenu.is_some()
        && let Some(x) = noeuds.sur_la_piste()
    {
        r.tenu = Some(portee_en(x, max));
    }
    let lache = r.tenu.filter(|_| !souris.pressed(MouseButton::Left));
    let (mode, portee) = match clic {
        Some(BoutonTir::Mode(m)) => (Some(m), None),
        Some(BoutonTir::Auto) => (None, Some(None)),
        _ => (None, lache),
    };
    let maintenant = temps.elapsed_secs();
    if let Some(p) = portee {
        (r.tenu, r.parti) = (None, Some((p, maintenant + ATTENTE)));
    }
    if (mode.is_some() || portee.is_some())
        && let Some(c) = connection.as_deref().filter(|_| s.status == ConnectionStatus::Connected)
    {
        let changer = |c: &mut ConsigneTir| {
            c.mode = mode.unwrap_or(c.mode);
            c.portee = portee.unwrap_or(c.portee);
        };
        envoyer(c, reglages(s, sel.selection.0.iter().copied(), changer), formation_choisie(s, &sel), &mut *toast);
    }
    let mut c = commune(armes.keys().map(|n| s.consigne_tir(*n)));
    r.parti = r.parti.filter(|(p, fin)| maintenant < *fin && c.portee != Some(*p));
    c.portee = r.tenu.or(r.parti.map(|(p, _)| p)).or(c.portee);
    let sur_la_portee = matches!(survol, Some((BoutonTir::Piste | BoutonTir::Auto, _)));
    r.survol = r.tenu.is_some() || sur_la_portee;
    noeuds.montrer(c, max, survol.map(|(b, _)| b));
}

/// Où l'on regarde.
#[derive(SystemParam)]
pub(super) struct Regard<'w, 's> {
    vue: Res<'w, VueRes>,
    globe: Res<'w, GlobeRes>,
    terrain: Res<'w, Terrain>,
    fenetres: Query<'w, 's, &'static Window>,
    cameras: Query<'w, 's, &'static GlobalTransform, With<CameraPrincipale>>,
}

/// Cercles de portée pendant le réglage, et ronds au-dessus des unités qui retiennent leur feu.
pub(super) fn dessiner(
    (state, sel, a): (Res<StateRes>, Res<SelectionRes>, Res<Affichage>),
    reglage: Res<ReglageTir>,
    regard: Regard,
    mut gizmos: Gizmos,
) {
    let (Some(v), Ok(f), Ok(camera)) = (&regard.vue.0, regard.fenetres.single(), regard.cameras.single()) else {
        return;
    };
    if *a != Affichage::Commandement || regard.globe.actif() {
        return;
    }
    let s = &state.0;
    let loin = v.distance(f.height());
    let relief = (loin <= crate::relief::VISIBLE).then_some(&*regard.terrain);
    if reglage.survol {
        for (centre, rayon) in cercles(s, &sel, reglage.tenu) {
            super::monde::cercle_au_sol(&mut gizmos, v, relief, centre, rayon, AMI);
        }
    }
    if loin > PORTEE_RONDS || s.consignes_tir.is_empty() {
        return;
    }
    let q = camera.rotation();
    let r = 7.0 * v.echelle;
    for (p, mode) in ronds(s, v.centre, loin, ECART_RONDS * v.echelle) {
        let c = sol(v, relief, p) + Vec3::Z * (2.5 + 2.0 * r);
        gizmos.circle(Isometry3d::new(c, q), r, CUIVRE).resolution(20);
        gizmos.circle(Isometry3d::new(c, q), r * 1.25, ENCRE).resolution(20);
        if mode == ModeTir::CessezLeFeu {
            let d = q * Vec3::new(r, r, 0.0) * std::f32::consts::FRAC_1_SQRT_2;
            gizmos.line(c - d, c + d, CUIVRE);
        }
    }
}

/// Portées à montrer au sol : une par tireur choisi, ou une seule autour d'eux s'ils sont nombreux. `tenu` : celle du
/// curseur.
fn cercles(s: &ClientState, sel: &SelectionRes, tenu: Option<Option<u16>>) -> Vec<(Pos, f32)> {
    let armes = tireurs(s, sel);
    let portee = |n: u32, max: f32| tenu.unwrap_or(s.consigne_tir(n).portee).map_or(max, |p| f32::from(p).min(max));
    let mut v: Vec<(Pos, f32)> = armes.iter().filter_map(|(n, (p, max))| Some(((*p)?, portee(*n, *max)))).collect();
    if v.len() > CERCLES {
        let rayon = v.iter().map(|x| x.1).fold(0.0, f32::max);
        let milieu = v[0].0;
        let n = v.len() as f32;
        let ecart = v.iter().map(|x| milieu.vector_to(x.0)).fold([0.0; 2], |e, d| [e[0] + d[0] / n, e[1] + d[1] / n]);
        v = vec![(milieu.offset(ecart), rayon)];
    }
    v
}

/// Unités en vue qui retiennent leur feu, à moins de `rayon` m de `centre` ; de celles qui se serrent à moins d'`ecart` m,
/// une seule par mode.
fn ronds(s: &ClientState, centre: Pos, rayon: f32, ecart: f32) -> Vec<(Pos, ModeTir)> {
    let mut v: Vec<(Pos, ModeTir)> = Vec::new();
    let embarques: BTreeSet<u32> = s.batiments.iter().flat_map(|b| b.occupants.iter().copied()).collect();
    for u in s.unites.iter().filter(|u| !embarques.contains(&u.numero) && u.pos.distance(centre) < rayon) {
        let mode = s.consigne_tir(u.numero).mode;
        if v.len() < RONDS && mode != ModeTir::Libre && !v.iter().any(|(p, m)| *m == mode && p.distance(u.pos) < ecart)
        {
            v.push((u.pos, mode));
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use beta1_common::protocol::PositionVue;

    use super::*;

    #[test]
    fn le_curseur_va_du_contact_a_la_portee_de_l_arme() {
        assert_eq!(portee_en(0.0, 800.0), Some(PORTEE_CONTACT));
        assert_eq!(portee_en(1.0, 800.0), None, "tout à droite : automatique");
        assert_eq!(portee_en(AU_BOUT - 0.001, 800.0), Some(800));
        assert_eq!((place_de(None, 800.0), place_de(Some(900), 800.0)), (1.0, 1.0));
        // Il revient là où on l'a laissé, à l'arrondi près, et monte toujours.
        let mut avant = 0;
        for k in 0..96 {
            let x = k as f32 / 100.0;
            let p = portee_en(x, 800.0).unwrap();
            assert!(p >= avant && (place_de(Some(p), 800.0) - x).abs() < 0.04, "{x} : {p} m");
            avant = p;
        }
        // Une arme qui ne porte pas plus loin que le contact.
        assert_eq!((portee_en(0.5, 10.0), place_de(Some(15), 10.0)), (Some(15), 1.0));
    }

    /// Choisie sur la carte ou le globe, une unité hors de vue se règle aussi.
    #[test]
    fn une_unite_hors_de_vue_a_ses_armes() {
        let ici = crate::commandement::tests::BREST;
        let positions = vec![PositionVue::new(7, 0, Sorte::Unite, ici), PositionVue::new(8, 0, Sorte::Unite, ici)];
        let s = ClientState { catalogue: Some(crate::app::essai::catalogue()), positions, ..default() };
        let mut sel = SelectionRes::default();
        sel.selection.0.insert(7);
        let t = tireurs(&s, &sel);
        assert_eq!(t.iter().map(|(n, x)| (*n, x.0.is_some(), x.1)).collect::<Vec<_>>(), [(7, true, 300.0)]);
    }

    #[test]
    fn ce_qu_elles_ont_en_commun() {
        let c = |mode, portee| ConsigneTir { mode, portee };
        let de = |l: &[ConsigneTir]| commune(l.iter().copied());
        assert_eq!(de(&[]), Commune::default());
        let (libre, pres) = (c(ModeTir::Libre, None), c(ModeTir::Libre, Some(100)));
        assert_eq!(de(&[libre, libre]), Commune { mode: Some(ModeTir::Libre), portee: Some(None) });
        assert_eq!(de(&[libre, pres, pres]), Commune { mode: Some(ModeTir::Libre), portee: None });
        assert_eq!(de(&[pres, c(ModeTir::Riposte, Some(100))]), Commune { mode: None, portee: Some(Some(100)) });
    }
}
