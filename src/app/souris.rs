//! Ce que vise la souris : désignation, choix et ordres des unités au clic.

#[allow(unused_imports)]
use super::*;
use crate::accostages::Accostages;
use crate::annonces::Annoncer;
use crate::carte_lieux::CarteLieux;
use crate::edifice;
use crate::interface::saisie::{SaisieOrdre, Saisir, Transbordement};
use crate::renvois::{self, Consulter};
use crate::sons::Retour;

/// Rayon de clic sur une unité (pixels).
pub(crate) const PIXELS_CLIC: f32 = 10.0;

/// Rayon affiché d'une unité : au moins 0,5 m, au moins 3 pixels.
pub(super) const RAYON_UNITE: f32 = 0.5;

pub(super) const PIXELS_UNITE: f32 = 3.0;

/// Rayon du rotor d'un aéronef à l'écran, au moins (pixels).
pub(super) const PIXELS_AERONEF: f32 = 6.0;

/// Taille minimale d'un véhicule à l'écran (pixels de rayon).
pub(super) const PIXELS_VEHICULE: f32 = 5.0;

/// Alt + clic (D-04) : ce que vise la souris et qui a une fiche, demandée au clic (`demandes`).
fn viser_fiche(
    ctx: &Contexte,
    (amas, lieu, sol): (Option<&crate::positions::Amas>, Option<(usize, Vec2)>, Option<Pos>),
    demandes: Option<&mut MessageWriter<Consulter>>,
) -> Prevision {
    let vise = renvois::sous(ctx, amas, lieu, sol);
    if let Some(d) = demandes {
        d.write(Consulter(vise.as_ref().map(|v| v.0)));
    }
    vise.map_or_else(|| Prevision::seul(Geste::Rien), |(_, objet)| Prevision::gauche(Geste::Consulter, objet))
}

/// Prévoit le prochain clic (surbrillance, curseur), et illumine ce qu'un clic vient de viser.
/// Avant [`souris_unites`], qui exécute le clic avec les mêmes règles.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn designer(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    terrain: Res<Terrain>,
    (boutons, clavier): (Res<ButtonInput<MouseButton>>, Res<ButtonInput<KeyCode>>),
    (sel, saisie): (Res<SelectionRes>, Res<SaisieOrdre>),
    (interface, affichage): (Res<crate::interface::SourisSurInterface>, Res<crate::interface::Affichage>),
    (patrouillage, pose, trace): (
        Res<crate::interface::patrouille::Patrouillage>,
        Res<crate::constructions::Pose>,
        Res<crate::interface::parcours::Trace>,
    ),
    (ex, icones, accostages, lieux, survole): (
        Res<Extrapolees>,
        Res<crate::positions::IconesCarte>,
        Res<Accostages>,
        Res<CarteLieux>,
        Res<crate::carte_lieux::Survole>,
    ),
    (temps, cinema, oeil): (Res<Time>, Res<crate::cinema::Cinema>, Res<Oeil>),
    (ciblage, mut consulter): (Res<crate::interface::dissuasion::Ciblage>, MessageWriter<Consulter>),
    mut appui: Local<Option<(Vec2, bool)>>,
    mut d: ResMut<Designation>,
    mut eclats: ResMut<Eclats>,
) {
    let d = &mut *d;
    *d = Designation::default();
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    let Some(curseur) = f.cursor_position().filter(|_| !interface.0 && !cinema.actif) else {
        *appui = None;
        return;
    };
    if patrouillage.actif {
        d.prevision = Prevision::seul(Geste::Tracer);
        return;
    }
    if let Some(libre) = pose.posable(*affichage) {
        d.prevision = Prevision::seul(if libre { Geste::Construire } else { Geste::Bloque });
        return;
    }
    use crate::constructions::Outil;
    let outil = (*affichage == crate::interface::Affichage::Construction).then_some(pose.outil);
    let ouvrage = matches!(outil, Some(Outil::Demonter | Outil::Deplacer));
    // Alt : un clic mène à l'encyclopédie, dans tous les affichages, sauf un outil ou un tir en main.
    let alt = !ouvrage && !ciblage.actif() && renvois::alt(&clavier);
    if !ouvrage && !alt && *affichage != crate::interface::Affichage::Commandement {
        return;
    }
    let maintenant = temps.elapsed_secs();
    // Un clic : bouton gauche relâché là où il a été pressé (sinon, la caméra glisse).
    if boutons.just_pressed(MouseButton::Left) {
        *appui = Some((curseur, alt));
    }
    let glisse = boutons.pressed(MouseButton::Left) && appui.is_some_and(|a| a.0.distance(curseur) > 4.0);
    let relache = if boutons.just_released(MouseButton::Left) { appui.take() } else { None };
    let relache = relache.filter(|a| a.0.distance(curseur) <= 4.0);
    let (clic, consulte) = (relache.is_some(), relache.is_some_and(|a| a.1));
    if glisse {
        return;
    }
    let sol = point_sous(curseur, v, &globe, &terrain, &cameras);
    let maj = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if ouvrage {
        (d.prevision, d.possibles) = match outil {
            Some(Outil::Deplacer) => designation::deplacement(&state.0, sol, maj),
            _ => (designation::demontage(&state.0, sol, maj), Vec::new()),
        };
        if let Some(o) = d.prevision.objet.clone().filter(|_| clic) {
            eclats.eclairer(o, maintenant);
        }
        return;
    }
    let mut ctx = Contexte::new(&state.0, &sel, &saisie, &ex, &terrain, (PIXELS_CLIC * v.echelle).max(1.5));
    (ctx.oeil, ctx.accostages, ctx.lieux) = (oeil.0, Some(&*accostages), Some(&*lieux));
    let amas = crate::positions::sous(&icones.amas, curseur).filter(|_| icones.actives);
    if alt || consulte {
        d.prevision = viser_fiche(&ctx, (amas, survole.lieu(), sol), consulte.then_some(&mut consulter));
        return;
    }
    // Une icône de la carte ou du globe passe avant le sol, sauf quand un ordre attend sa cible.
    let amas = amas.filter(|_| !saisie.en_saisie());
    d.prevision = match (amas, sol) {
        (Some(a), _) => Prevision::gauche(Geste::Choisir, Objet::Icone(a.centre)),
        (None, Some(p)) => ctx.prevoir(p),
        (None, None) => return,
    };
    if let Some(p) = sol {
        d.possibles = ctx.possibles(p);
        // Maj tenue : un point de passage, là où le clic droit donnerait un ordre.
        if maj
            && (trace.en_cours() || d.prevision.droit)
            && let Some(passage) = crate::interface::parcours::prevoir(&trace, &ctx, p)
        {
            d.prevision = passage;
        }
    }
    let p = &d.prevision;
    let vise = if matches!(p.geste, Geste::Refus(_)) {
        None
    } else if clic {
        // Le bouton gauche choisit, même là où le droit donnerait un ordre.
        let choisi = || selection::plus_proche(&ctx.cibles(), sol?, ctx.rayon).map(Objet::Numero);
        if p.droit { choisi() } else { p.objet.clone() }
    } else if boutons.just_pressed(MouseButton::Right) {
        let aller = || sol.filter(|p| !ctx.droit(*p).is_empty()).map(Objet::Sol);
        if p.droit { p.objet.clone() } else { aller() }
    } else {
        None
    };
    if let Some(o) = vise {
        eclats.eclairer(o, maintenant);
    }
}

/// Dessine la surbrillance et les choix possibles, sur le relief ou la carte.
#[allow(clippy::too_many_arguments)]
pub(super) fn designer_dessin(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    fenetres: Query<&Window>,
    terrain: Res<Terrain>,
    ex: Res<Extrapolees>,
    (temps, acces): (Res<Time>, Res<crate::accessibilite::Accessibilite>),
    d: Res<Designation>,
    mut eclats: ResMut<Eclats>,
    mut designes: Gizmos<designation::TraitsDesignes>,
    mut possibles: Gizmos<designation::TraitsPossibles>,
    sel: Res<SelectionRes>,
) {
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    if globe.actif() {
        return;
    }
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let tours = crate::postes::Tours::vues(relief, &state.0);
    let scene = designation::Scene { vue: v, relief, state: &state.0, ex: &ex, tours };
    designation::dessiner(
        &scene,
        &d,
        &mut eclats,
        (temps.elapsed_secs(), acces.epilepsie),
        &mut designes,
        &mut possibles,
    );
    // Le bâtiment ou la construction dont la fiche est ouverte, tant que rien n'est choisi.
    let ouvert = sel.edifice.filter(|_| sel.selection.0.is_empty());
    if let Some(contour) = ouvert.and_then(|e| edifice::contour(&state.0, &terrain, e)) {
        designation::cerner_fiche(&scene, &mut designes, contour);
    }
}

/// Point du monde sous le curseur ; sur le globe, dans le territoire le plus proche.
pub(crate) fn point_sous(
    c: Vec2,
    v: &Vue,
    globe: &GlobeRes,
    terrain: &Terrain,
    cameras: &Query<(&Camera, &GlobalTransform)>,
) -> Option<Pos> {
    match sous(c, v, globe, terrain, cameras)? {
        Sous::Sol(p) => Some(p),
        Sous::Globe(g) => globe.globe.as_ref()?.lieu(g),
    }
}

/// Clic gauche bref : choisir ; Maj + glisser : rectangle ; clic droit : y aller (sur un
/// hélicoptère posé ou un véhicule : embarquer ; sur un bâtiment : entrer) ; T : tenir ;
/// B : débarquer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn souris_unites(
    connection: Option<NonSend<Connection>>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    fenetres: Query<&Window>,
    cameras: Query<(&'static Camera, &'static GlobalTransform)>,
    (terrain, lieux, accostages): (Res<Terrain>, Res<CarteLieux>, Res<Accostages>),
    (clavier, touches): (Res<ButtonInput<KeyCode>>, Res<crate::options::Touches>),
    boutons: Res<ButtonInput<MouseButton>>,
    (mut sel, saisie, mut saisir, disposition): (
        ResMut<SelectionRes>,
        Res<SaisieOrdre>,
        MessageWriter<Saisir>,
        Res<crate::interface::dispositions::Choisie>,
    ),
    mut appui: Local<Option<(Vec2, bool)>>,
    interface: Res<crate::interface::SourisSurInterface>,
    affichage: Res<crate::interface::Affichage>,
    (mut toast, mut retours): (MessageWriter<crate::annonces::Annonce>, MessageWriter<Retour>),
    patrouillage: Res<crate::interface::patrouille::Patrouillage>,
    (ex, icones, oeil, ciblage): (
        Res<Extrapolees>,
        Res<crate::positions::IconesCarte>,
        Res<Oeil>,
        Res<crate::interface::dissuasion::Ciblage>,
    ),
) {
    let Some(v) = &vue.0 else { return };
    // Construction et logistique ont leurs propres clics, le ciblage nucléaire aussi.
    if patrouillage.actif || ciblage.actif() {
        *appui = None;
        return;
    }
    if *affichage != crate::interface::Affichage::Commandement {
        *appui = None;
        if saisie.viser.is_some()
            || saisie.decontaminer
            || saisie.transvaser
            || saisie.installer
            || saisie.mobiliser.is_some()
            || saisie.choisir_depot
            || saisie.transborder != Transbordement::Non
        {
            saisir.write(Saisir::QuitterCommandement);
        }
        return;
    }
    let Ok(f) = fenetres.single() else { return };
    let r = Regard {
        v,
        hauteur: f.height(),
        curseur: f.cursor_position(),
        globe: &globe,
        terrain: &terrain,
        cameras: &cameras,
        state: &state.0,
        ex: &ex,
        oeil: oeil.0,
        icones: &icones,
        accostages: &accostages,
        lieux: &lieux,
        saisie: &saisie,
    };
    let maj = clavier.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if state.is_changed() || sel.is_changed() {
        retenir(&mut sel, &state.0, v.centre);
    }
    // Un clic sur un panneau ne va pas au monde ; avec Alt, il va à l'encyclopédie ([`designer`]).
    if boutons.just_pressed(MouseButton::Left)
        && let Some(c) = r.curseur
        && !interface.0
        && !renvois::alt(&clavier)
    {
        *appui = Some((c, false));
    }
    if clavier.just_pressed(KeyCode::Escape) {
        saisir.write(Saisir::Abandonner);
        sel.edifice = None;
    }
    if let Some(unites) = raccourcis(&sel, &mut saisir, &state.0, (&clavier, &touches), &mut toast) {
        sel.selection.0 = unites;
    }
    // Un ordre attend sa cible : le clic la lui donne.
    let en_saisie = saisie.en_saisie();
    let mut cible = None;
    if let (Some((debut, bouge)), Some(c)) = (appui.as_mut(), r.curseur)
        && boutons.pressed(MouseButton::Left)
    {
        *bouge |= debut.distance(c) > 4.0;
        if *bouge && maj {
            sel.rectangle = Some((*debut, c));
        }
    }
    if boutons.just_released(MouseButton::Left)
        && let Some((debut, bouge)) = appui.take()
    {
        cible = relacher(&r, &mut sel, (debut, bouge), maj, en_saisie, (&mut saisir, &mut retours));
        sel.rectangle = None;
    }
    let Some(connection) = connection else { return };
    if state.0.status != ConnectionStatus::Connected {
        return;
    }
    // Avec Maj, le clic droit pose un point de passage ([`crate::interface::parcours`]).
    let droit = boutons.just_pressed(MouseButton::Right) && !interface.0 && !maj;
    let droit = droit.then(|| r.curseur.and_then(|c| r.monde(c)));
    let (ordres, navette, message) = ordres_du_clic(&r, &sel, cible, droit.flatten(), &clavier, &touches);
    // La cible est donnée : la saisie est finie, sauf si elle ne convenait pas.
    if cible.is_some() && message.is_none() {
        saisir.write(Saisir::Abandonner);
    }
    if let Some(m) = message {
        toast.montrer(m);
    }
    if let Some(suite) = navette {
        retours.write(Retour::Choix);
        saisir.write(suite);
    }
    // Un navire choisi seul, sans embarcations, hors d'un port : son ordre Débarquer est une navette d'engins.
    if ordres.iter().any(|(_, o)| *o == beta1_common::protocol::Consigne::Debarquer)
        && let Some(n) = crate::interface::navire_a_debarquer(&sel, &state.0, &accostages)
    {
        saisir.write(Saisir::Transborder(n));
        return;
    }
    let (ordres, refus) = juger(ordres, (&state.0, &sel), &lieux, disposition.0);
    transmettre(&connection, (&state.0, &sel), ordres, (&mut toast, &mut retours));
    // Après la confirmation de ce qui part, qui la cacherait.
    if let Some(pourquoi) = refus {
        toast.montrer(pourquoi);
    }
}

/// Ce qui part de ces ordres : on n'envoie personne se poser, s'entretenir ou naviguer où c'est impossible, et ceux qui vont
/// au même point s'y rangent en `disposition` (D-01). Rend aussi pourquoi certains ne partent pas.
fn juger(
    mut ordres: crate::ordres::Ordres,
    (s, sel): (&crate::state::ClientState, &SelectionRes),
    lieux: &CarteLieux,
    disposition: beta1_common::protocol::Disposition,
) -> (crate::ordres::Ordres, Option<String>) {
    if ordres.is_empty() {
        return (ordres, None);
    }
    // Avions : pas d'ordre de se poser vers une piste trop courte ou sans emplacement libre, qu'on les voie ou non.
    let vols = crate::pistes::choisis(s, &sel.selection.0, &sel.connues.aeronefs(&s.aeronefs));
    let sans_piste = crate::pistes::filtrer(&mut ordres, &vols, &s.pistes);
    let au_sol = crate::entretien::filtrer(&mut ordres, &s.aeronefs, |p| lieux.entretient(s, p));
    let refus = au_sol.or(crate::coques::filtrer(&mut ordres, &s.navires)).map(str::to_owned);
    let refus = refus.or_else(|| sans_piste.map(|r| format!("Se poser : {}", crate::pistes::en_clair(r))));
    ordres.retain(|(n, c)| !n.is_empty() || c.sans_unite());
    if !ordres.is_empty() {
        let autres = hors_sol(s, sel);
        crate::interface::dispositions::donner(&mut ordres, disposition, |n| autres.contains(&n));
    }
    (ordres, refus)
}

/// Ce qui vole, flotte ou roule sur des rails, parmi ce qui est choisi et connu : cela ne se range pas à terre.
fn hors_sol(s: &crate::state::ClientState, sel: &SelectionRes) -> BTreeSet<u32> {
    use beta1_common::protocol::Sorte;
    let loin = s.positions.iter().filter(|p| p.sorte != Sorte::Unite).map(|p| p.numero);
    let mut v: BTreeSet<u32> = loin.chain(s.haute_mer.numeros()).collect();
    v.extend(sel.connues.aeronefs(&s.aeronefs).iter().map(|a| a.numero));
    v.extend(sel.connues.navires(&s.navires).iter().map(|n| n.numero));
    v.extend(s.trains_parmi(&sel.selection.0));
    v
}

/// Envoie les ordres d'un clic : à la formation choisie, s'il y en a une ; les engins qui viennent la chercher, ou que le
/// navire choisi envoie prendre des stocks (G-06), n'en sont pas, et reçoivent le leur.
fn transmettre(
    connection: &Connection,
    (state, sel): (&crate::state::ClientState, &SelectionRes),
    ordres: Vec<(Vec<u32>, beta1_common::protocol::Consigne)>,
    (toast, retours): (&mut impl Annoncer, &mut MessageWriter<Retour>),
) {
    use beta1_common::protocol::Consigne;
    let appeles = |n: &[u32]| !n.iter().any(|n| sel.selection.0.contains(n));
    let (engins, ordres): (Vec<_>, Vec<_>) = ordres.into_iter().partition(|(n, c)| match c {
        Consigne::Rembarquer { .. } | Consigne::Reprendre { .. } => appeles(n),
        _ => false,
    });
    if !engins.is_empty() {
        crate::interface::envoyer(connection, engins, None, toast, retours);
    }
    if !ordres.is_empty() {
        // Décoller ne va qu'aux avions posés : à leur formation seulement si ce sont tous les siens.
        let partiel = matches!(&ordres[..], [(n, Consigne::Patrouiller(_)), ..] if n.len() < sel.selection.0.len());
        let formation = if partiel { None } else { crate::interface::formation_choisie(state, sel) };
        crate::interface::envoyer(connection, ordres, formation, toast, retours);
    }
}

/// Après un état reçu, vu de `vue` : ce qui reste choisi, et ce qu'on en sait.
fn retenir(sel: &mut SelectionRes, s: &crate::state::ClientState, vue: Pos) {
    let recu = crate::selection::Recu {
        unites: &s.unites,
        aeronefs: &s.aeronefs,
        munitions: &s.munitions,
        navires: &s.navires,
        trains: &s.trains,
        de_loin: s.de_loin(),
        embarquees: {
            let a_bord = s.organigramme.embarquees(&sel.selection.0).into_keys();
            a_bord.chain(s.a_bord_de_vehicules(&sel.selection.0)).collect()
        },
        au_large: s.haute_mer.au_large().map(|t| t.numero).collect(),
    };
    sel.connues.retenir(&mut sel.selection, &recu, vue);
}

/// Ce que voit la souris : la vue et sa caméra, le monde reçu et dessiné.
struct Regard<'a, 'w, 's> {
    v: &'a Vue,
    /// Hauteur de la fenêtre (pixels).
    hauteur: f32,
    curseur: Option<Vec2>,
    globe: &'a GlobeRes,
    terrain: &'a Terrain,
    cameras: &'a Query<'w, 's, (&'static Camera, &'static GlobalTransform)>,
    state: &'a crate::state::ClientState,
    ex: &'a Extrapolees,
    oeil: Option<(Pos, f32)>,
    icones: &'a crate::positions::IconesCarte,
    accostages: &'a Accostages,
    lieux: &'a CarteLieux,
    /// Ordre en cours de saisie, qui attend sa cible.
    saisie: &'a SaisieOrdre,
}

impl Regard<'_, '_, '_> {
    /// Point du monde sous le pixel `c`.
    fn monde(&self, c: Vec2) -> Option<Pos> {
        point_sous(c, self.v, self.globe, self.terrain, self.cameras)
    }

    /// Ce que le prochain clic désignerait ([`designation`]), au rayon de clic.
    fn contexte<'a>(&'a self, sel: &'a SelectionRes) -> Contexte<'a> {
        let rayon = (PIXELS_CLIC * self.v.echelle).max(1.5);
        let mut ctx = Contexte::new(self.state, sel, self.saisie, self.ex, self.terrain, rayon);
        (ctx.oeil, ctx.accostages, ctx.lieux) = (self.oeil, Some(self.accostages), Some(self.lieux));
        ctx
    }
}

/// Raccourcis de la sélection : décontaminer une zone, sécuriser une commune, décharger, choisir l'échelon supérieur (D-01).
fn raccourcis(
    sel: &SelectionRes,
    saisir: &mut MessageWriter<Saisir>,
    s: &crate::state::ClientState,
    (clavier, touches): (&ButtonInput<KeyCode>, &crate::options::Touches),
    toast: &mut impl Annoncer,
) -> Option<BTreeSet<u32>> {
    use crate::{commandement::Ordre, options::Action};
    let vises = [
        (Action::Decontaminer, Ordre::Decontaminer, Saisir::Decontaminer),
        (Action::Securiser, Ordre::Securiser, Saisir::Securiser),
        (Action::Decharger, Ordre::Decharger, Saisir::Decharger),
    ];
    for (_, ordre, saisie) in vises.into_iter().filter(|x| touches.juste(x.0, clavier)) {
        // Choisies vues ou non (la sélection survit au dézoom).
        let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
        match crate::commandement::possible(ordre, &sel.selection, &unites, &aeronefs, s.catalogue.as_ref()) {
            Ok(()) => {
                saisir.write(saisie);
            }
            Err(pourquoi) => toast.montrer(pourquoi.to_owned()),
        }
    }
    // Échelon supérieur : la sélection devient toute la formation au-dessus d'elle.
    if !touches.juste(Action::EchelonSuperieur, clavier) {
        return None;
    }
    let o = &s.organigramme;
    let textes = sel.textes.clone().unwrap_or_default();
    // D'abord ceux qui commandent, sans leurs subordonnés.
    if let Some((f, eux)) = o.commandement_autour(&sel.selection.0) {
        toast.montrer(format!("Choisi : groupe de commandement, {}", o.nom(f, s.catalogue.as_ref(), &textes)));
        return Some(eux);
    }
    // Un véhicule d'aucune formation : celle de ses passagers.
    let porte = || s.passagers.get(sel.selection.0.first().filter(|_| sel.selection.0.len() == 1)?);
    let passagers = || o.commune(&porte()?.iter().map(|p| p.numero).collect());
    let Some(f) = o.superieure(&sel.selection.0).or_else(passagers) else {
        if !sel.selection.0.is_empty() {
            toast.montrer("Aucun échelon au-dessus".to_owned());
        }
        return None;
    };
    toast.montrer(format!("Choisie : {}", o.nom(f, s.catalogue.as_ref(), &textes)));
    Some(o.unites(f))
}

/// Clic gauche relâché, appuyé en `debut` (`bouge` : glissé) : la cible d'un ordre en attente
/// (rendue), un dépôt de la liste des lots, une icône, une unité, un bâtiment ou une construction, ou le
/// rectangle d'un glisser avec Maj.
fn relacher(
    r: &Regard,
    sel: &mut SelectionRes,
    (debut, bouge): (Vec2, bool),
    maj: bool,
    saisie: bool,
    (saisir, retours): (&mut MessageWriter<Saisir>, &mut MessageWriter<Retour>),
) -> Option<Pos> {
    let rayon = (PIXELS_CLIC * r.v.echelle).max(1.5);
    let (unites, depot) = {
        let ctx = r.contexte(sel);
        let sur_depot = |c: Vec2| r.monde(c).and_then(|p| ctx.depot_sous(p));
        (ctx.cibles(), r.curseur.filter(|_| r.saisie.choisir_lot && !bouge).and_then(sur_depot))
    };
    match (bouge, maj, r.curseur) {
        (false, _, Some(c)) if saisie => return r.monde(c),
        // Liste des lots ouverte : un clic sur un dépôt l'y ouvre, ou le choisit.
        (false, _, Some(_)) if depot.is_some() => {
            retours.write(Retour::Choix);
            saisir.write(Saisir::Depot(depot.unwrap_or_default()));
        }
        (false, _, Some(c)) => match crate::positions::sous(&r.icones.amas, c).filter(|_| r.icones.actives) {
            // Une icône de la carte ou du globe : toutes les unités qu'elle réunit.
            Some(a) => {
                sel.selection.choisir(&a.numeros, maj);
                retours.write(Retour::Choix);
            }
            None => match r.monde(c) {
                Some(p) => {
                    sel.selection.cliquer(&unites, p, rayon, maj);
                    let unite = crate::selection::plus_proche(&unites, p, rayon);
                    // Sans unité dessous : la fiche du bâtiment ou de la construction.
                    let sous = || edifice::sous(r.state, r.terrain, r.oeil, p);
                    let edifice = if unite.is_none() && !maj { sous() } else { None };
                    if sel.edifice != edifice {
                        sel.edifice = edifice;
                    }
                    if unite.is_some() || edifice.is_some() {
                        retours.write(Retour::Choix);
                    }
                }
                None if !maj => sel.selection.0.clear(),
                None => {}
            },
        },
        (true, true, Some(c)) => {
            // Rectangle de l'écran : chaque cible y est prise à l'endroit où elle est dessinée.
            let relief = (r.v.distance(r.hauteur) <= crate::relief::VISIBLE).then_some(r.terrain);
            let camera = r.cameras.iter().find(|(c, _)| c.order == 0);
            let tours = crate::postes::Tours::vues(relief, r.state);
            let points = unites.iter().filter_map(|u| {
                let (cam, gt) = camera.filter(|_| !r.globe.actif())?;
                // Une coque, une voiture : la cible y est déjà.
                let p = if u.axe == [0.0; 2] { r.ex.position(u.numero).unwrap_or(u.pos) } else { u.pos };
                let h = relief.and(r.ex.hauteur(u.numero)).unwrap_or(0.0).max(tours.hauteur(p));
                let h = h.max(relief.map_or(0.0, |t| t.tablier(p, None)));
                let e = cam.world_to_viewport(gt, sol(r.v, relief, p) + Vec3::Z * h).ok()?;
                Some((u.numero, e.to_array()))
            });
            // Et les icônes de la carte ou du globe, à leur place à l'écran.
            let amas = r
                .icones
                .amas
                .iter()
                .filter(|_| r.icones.actives)
                .flat_map(|a| a.numeros.iter().map(move |&n| (n, a.centre.to_array())));
            sel.selection.rectangle(points.chain(amas), debut.to_array(), c.to_array(), false);
        }
        _ => {}
    }
    None
}

/// Ordres d'un clic (unités, consigne), navette dont il désigne le navire, refus à montrer.
type OrdresDuClic = (crate::ordres::Ordres, Option<Saisir>, Option<String>);

/// Ordres que donne le point `p`, cible de l'ordre en attente, et la saisie qui le suit s'il en faut un second.
fn a_la_cible(r: &Regard, sel: &SelectionRes, ctx: &Contexte, p: Pos) -> (crate::ordres::Ordres, Option<Saisir>) {
    use beta1_common::protocol::Consigne;
    let rayon = (PIXELS_CLIC * r.v.echelle).max(1.5);
    let c = r.state.catalogue.as_ref();
    let mut navette = None;
    let ordres = if let Some((depot, ressource, quantite)) = r.saisie.lot {
        let fret = crate::commandement::porteurs_fret(&sel.selection, &ctx.unites, &ctx.aeronefs, c);
        let vers = crate::commandement::destination(p, &r.state.depots, &ctx.ravitaillables(&fret), rayon);
        vec![(fret, Consigne::Charger { depot, ressource, quantite, vers, navette: r.saisie.navette })]
    } else if let Some(depot) = r.saisie.ravitailler {
        let fret = crate::commandement::vehicules_fret(&sel.selection, &ctx.unites, c);
        match crate::commandement::destination(p, &[], &ctx.ravitaillables(&fret), rayon) {
            beta1_common::protocol::Destination::Unite(unite) => {
                vec![(fret, Consigne::Ravitailler { unite, depot })]
            }
            _ => Vec::new(),
        }
    } else if r.saisie.transvaser {
        let fret = crate::commandement::vehicules_fret(&sel.selection, &ctx.unites, c);
        ctx.receveur(p).map(|vers| (fret, Consigne::Transvaser { vers })).into_iter().collect()
    } else if let Transbordement::Plage(navire) = r.saisie.transborder {
        vec![(r.saisie.engins.clone(), Consigne::Transborder { navire, plage: p })]
    } else if let Transbordement::Greve(navire) = r.saisie.transborder {
        let consigne = Consigne::Rembarquer { navire, plage: p };
        vec![(r.saisie.engins.clone(), consigne.clone()), (ctx.au_sol(), consigne)]
    } else if r.saisie.transborder == Transbordement::Navire {
        navette = ctx.a_vider(p).map(Saisir::Transborder);
        Vec::new()
    } else if r.saisie.decontaminer {
        let a_pied = ctx.unites.iter().filter(|u| u.vehicule.is_none()).map(|u| u.numero);
        let mut fantassins: Vec<u32> = a_pied.filter(|n| sel.selection.0.contains(n)).collect();
        fantassins.sort_unstable();
        vec![(fantassins, Consigne::Decontaminer { zone: p })]
    } else if r.saisie.installer {
        vec![crate::colons::ordre(&ctx.navires, c, |n| sel.selection.0.contains(&n), p)]
    } else if let Some(modele) = r.saisie.mobiliser {
        vec![crate::mobilisation::ordre(modele, p)]
    } else if r.saisie.viser == Some(crate::commandement::Ordre::Securiser) {
        vec![(ctx.au_sol(), Consigne::Securiser { zone: p })]
    } else if r.saisie.viser == Some(crate::commandement::Ordre::Decharger) {
        let fret = crate::commandement::porteurs_fret(&sel.selection, &ctx.unites, &ctx.aeronefs, c);
        vec![(fret, Consigne::Decharger { vers: ctx.ou_decharger(p) })]
    } else if r.saisie.viser == Some(crate::commandement::Ordre::Embarquer)
        && let Some(n) = ctx.rembarque_sous(p)
    {
        navette = Some(Saisir::Rembarquer(n));
        Vec::new()
    } else if let Some(vols) = ctx.ordres_de_vol(p) {
        vols
    } else {
        // Rejoindre, Embarquer, Approvisionner : comme un clic droit.
        ctx.droit(p)
    };
    (ordres, navette)
}

/// Ordres que vaut ce clic, comme la prévision les annonce ([`crate::designation`]) : la
/// `cible` d'un ordre en attente, le point du clic `droit`, ou un raccourci (Tenir,
/// Débarquer, Monter) ; et le navire d'une navette ou d'un rembarquement, le refus à montrer.
fn ordres_du_clic(
    r: &Regard,
    sel: &SelectionRes,
    cible: Option<Pos>,
    droit: Option<Pos>,
    clavier: &ButtonInput<KeyCode>,
    touches: &crate::options::Touches,
) -> OrdresDuClic {
    use beta1_common::protocol::Consigne;
    let ctx = r.contexte(sel);
    let refus = |p: Pos| match ctx.prevoir(p).geste {
        Geste::Refus(pourquoi) => Some(format!("{pourquoi} (Échap : annuler)")),
        _ => None,
    };
    let (mut navette, mut message) = (None, None);
    let ordres = if let Some(p) = cible {
        message = refus(p);
        if message.is_some() {
            Vec::new()
        } else {
            let (ordres, suite) = a_la_cible(r, sel, &ctx, p);
            navette = suite;
            ordres
        }
    } else if let Some(p) = droit {
        let vider = || ctx.navette_sous(p).map(|(navire, _)| Saisir::Transborder(navire));
        navette = ctx.rembarque_sous(p).map(Saisir::Rembarquer).or_else(vider);
        let ordres = match ctx.reprise_sous(p) {
            _ if navette.is_some() => Vec::new(),
            Some(reprise) => vec![reprise],
            None => ctx.droit(p),
        };
        // Un navire où l'on ne monte pas : dire pourquoi.
        message = ctx.refus_a_bord(p).filter(|_| navette.is_none() && ordres.is_empty()).map(str::to_owned);
        ordres
    } else if touches.juste(crate::options::Action::Tenir, clavier) {
        // Les munitions en vol choisies ne reçoivent pas d'ordre.
        let commandables = ctx.unites.iter().map(|u| u.numero).chain(ctx.aeronefs.iter().map(|a| a.numero));
        let mut n: Vec<u32> = commandables
            .filter(|n| sel.selection.0.contains(n))
            .chain(ctx.navires_choisis())
            .chain(ctx.trains_choisis())
            .chain(ctx.lointaines())
            .chain(ctx.embarquees())
            .collect();
        n.sort_unstable();
        vec![(n, Consigne::Tenir)]
    } else if touches.juste(crate::options::Action::Debarquer, clavier) {
        let mut n = sel.selection.contenants(&ctx.unites, &ctx.aeronefs);
        n.extend(ctx.navires_choisis());
        n.extend(ctx.trains_choisis());
        n.extend(r.state.a_bord_de_vehicules(&sel.selection.0));
        n.sort_unstable();
        vec![(n, Consigne::Debarquer)]
    } else if touches.juste(crate::options::Action::Monter, clavier) {
        let mut n = ctx.au_sol();
        n.extend(ctx.embarquees());
        vec![(n, Consigne::Monter)]
    } else {
        Vec::new()
    };
    (ordres, navette, message)
}

/// Textes du catalogue, une fois reçu (noms des unités de la sélection).
pub(super) fn textes_selection(state: Res<StateRes>, mut sel: ResMut<SelectionRes>) {
    if sel.textes.is_none()
        && let Some(c) = &state.0.catalogue
    {
        sel.textes = Some(Textes::new(c));
    }
}

/// Cadre du rectangle de sélection, à l'écran.
#[derive(Component)]
pub(crate) struct CadreSelection;

/// Cadre du rectangle de sélection : un nœud d'interface, dans le plan de l'écran.
pub(super) fn cadre_selection(
    mut commands: Commands,
    sel: Res<SelectionRes>,
    mut cadre: Query<&mut Node, With<CadreSelection>>,
) {
    let Ok(mut n) = cadre.single_mut() else {
        commands.spawn((
            CadreSelection,
            Node {
                position_type: PositionType::Absolute,
                border: UiRect::all(px(1)),
                display: Display::None,
                ..default()
            },
            BorderColor::all(crate::charte::PAPIER),
            BackgroundColor(Color::srgba(0.93, 0.89, 0.82, 0.08)),
            GlobalZIndex(10),
            // Le monde se voit au travers, même en contraste élevé.
            crate::interface::acces::SansContraste,
        ));
        return;
    };
    match sel.rectangle {
        Some((a, b)) => {
            let (min, max) = (a.min(b), a.max(b));
            let k = crate::accessibilite::echelle_ui();
            crate::charte::placer(&mut n, min / k);
            n.width = px((max.x - min.x) / k);
            n.height = px((max.y - min.y) / k);
        }
        None => crate::charte::cacher(&mut n),
    }
}
