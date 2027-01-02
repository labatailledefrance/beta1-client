//! Navires, aéronefs, munitions et plateformes dessinés, à leur position extrapolée ; les unités à terre, dans
//! [`super::unites`].

use beta1_common::geo::cap_radians;
use beta1_common::protocol::Patrouille;

#[allow(unused_imports)]
use super::*;
use crate::houle::{Flottement, Houle};
use crate::liseres;
use crate::mesure::chronometrer;
use crate::vehicules::VITESSE_ROTOR;
use crate::vol::{self, Plafond};
use crate::vue::lisse;

/// Rayon de l'anneau aux pieds d'un zombie qui chasse, et d'un soldat qui n'est pas choisi (m).
pub(super) const ANNEAU_PIEDS: f32 = 0.6;

/// Au-delà de cette échelle (m par pixel), plus de zombies individuels : la densité partout.
pub(super) const ECHELLE_FOULE: f32 = 5.0;

/// Mitrailleuse de sabord d'un hélicoptère : à cette distance de son axe et à cette hauteur
/// au-dessus de ses roues (m), celles du NH90.
pub(super) const PORTE: Vec2 = Vec2::new(2.2, 1.9);

/// Essais : avec `LBDF_MESURE=1`, toutes les 5 s, la part des unités interpolées,
/// prolongées et figées (états en retard), et la régularité du mouvement des
/// unités en marche : écart de la vitesse affichée d'une image à la vitesse des
/// états reçus (moyen, et part des images à plus de 50 % : les à-coups).
#[derive(Default)]
pub(super) struct MesureUnites {
    pub(super) duree: f32,
    pub(super) bilan: crate::extrapolation::Bilan,
    pub(super) ecarts: f32,
    pub(super) marches: u32,
    pub(super) acoups: u32,
    pub(super) avant: BTreeMap<u32, Pos>,
}

pub(super) fn mesurer_unites(temps: Res<Time>, ex: Res<Extrapolees>, mut m: Local<MesureUnites>) {
    if std::env::var_os("LBDF_MESURE").is_none() {
        return;
    }
    let dt = temps.delta_secs();
    let e = &ex.unites.extrapolation;
    let b = e.bilan();
    m.duree += dt;
    m.bilan.interpolees += b.interpolees;
    m.bilan.prolongees += b.prolongees;
    m.bilan.figees += b.figees;
    let mut avant = BTreeMap::new();
    for (n, p) in e.affichees() {
        if let (Some(q), Some(mv)) = (m.avant.get(&n), e.mouvement(n))
            && mv.vitesse > 0.5
            && dt > 0.0
        {
            let v = q.vector_to(p);
            let ecart = (v[0].hypot(v[1]) / dt - mv.vitesse).abs() / mv.vitesse;
            m.ecarts += ecart;
            m.marches += 1;
            m.acoups += u32::from(ecart > 0.5);
        }
        avant.insert(n, p);
    }
    m.avant = avant;
    if m.duree >= 5.0 {
        let b = m.bilan;
        let total = (b.interpolees + b.prolongees + b.figees).max(1) as f32 / 100.0;
        let marches = m.marches.max(1) as f32;
        info!(
            "mesure des unités : {:.0} % interpolées, {:.1} % prolongées, {:.1} % figées ; en marche : \
             {} images-unités, écart moyen {:.0} %, à-coups {:.1} %",
            b.interpolees as f32 / total,
            b.prolongees as f32 / total,
            b.figees as f32 / total,
            m.marches,
            m.ecarts / marches * 100.0,
            m.acoups as f32 / marches * 100.0
        );
        let avant = std::mem::take(&mut m.avant);
        *m = MesureUnites { avant, ..Default::default() };
    }
}

/// Tick du dernier message de zombies, et instant (s) de sa réception.
#[derive(Default)]
pub(super) struct HorlogeZombies {
    pub(super) tick: u64,
    /// Temps du jeu (s) à la réception.
    pub(super) recu: f32,
}

/// Unités extrapolées, instant (s) de réception de leur dernier état et de l'image précédente.
#[derive(Default)]
pub(super) struct HorlogeUnites {
    pub(super) extrapolation: crate::extrapolation::Extrapolation,
    pub(super) tick: u64,
}

/// Unités et aéronefs estimés entre deux états, à chaque image ; avant le suivi
/// de la caméra et le dessin, qui lisent les mêmes positions.
pub(crate) fn extrapoler(
    state: Res<StateRes>,
    jeu: Res<TempsDuJeu>,
    temps: Res<Time>,
    terrain: Res<Terrain>,
    mut ex: ResMut<Extrapolees>,
) {
    let maintenant = jeu.0;
    let Extrapolees { unites, aeronefs, trains, horloge, ecarts, plafonds } = &mut *ex;
    let tick = state.0.tick_unites;
    if tick != unites.tick {
        unites.tick = tick;
        unites.extrapolation.recevoir_avec_navires(tick, &state.0.unites, &state.0.navires);
        aeronefs.0.tick = tick;
        let s = &state.0;
        aeronefs.0.extrapolation.recevoir_vols(tick, &s.aeronefs, &s.munitions, &s.plateformes);
        trains.0.recevoir_trains(tick, &state.0.trains);
        horloge.recevoir(maintenant, tick);
    }
    // Heure du serveur, sans la gigue du réseau ; avant tout état, celle du dernier tick.
    let serveur = horloge.maintenant(maintenant).unwrap_or(crate::extrapolation::secondes(tick));
    unites.extrapolation.avancer(serveur);
    aeronefs.0.extrapolation.avancer(serveur);
    trains.0.avancer(serveur);
    // Le serveur tient la hauteur au-dessus du sol : dessiné ainsi, un aéronef recopierait
    // chaque bosse du relief. Il vole au-dessus d'une altitude de référence (son plafond), qui
    // monte avant une crête de sa route et redescend doucement après ; en patrouille, le point
    // le plus haut du circuit (altitude fixe). Près du sol, elle rejoint le sol sous lui : il
    // se pose sur la piste. Munitions et plateformes partent du plafond de qui les lâche.
    let dt = temps.delta_secs();
    let ex = &aeronefs.0.extrapolation;
    let mut vus = std::collections::BTreeSet::new();
    let aeronefs_vus = state.0.aeronefs.iter().map(|a| {
        let voie = match (a.patrouille, a.phase) {
            (Some(c), beta1_common::protocol::PhaseVol::Croisiere) => Voie::Circuit(c),
            _ => Voie::Devant,
        };
        (a.numero, a.pos, voie, None)
    });
    let munitions = state.0.munitions.iter().map(|m| (m.numero, m.pos, Voie::Devant, Some(m.tireur)));
    for (numero, pos, voie, tireur) in aeronefs_vus.chain(munitions).collect::<Vec<_>>() {
        vus.insert(numero);
        let e = ex.position(numero).unwrap_or(pos);
        let altitude = |p: Pos| terrain.altitude(p);
        let h = ex.hauteur(numero).unwrap_or(0.0);
        let connu = altitude(e);
        // Le relief sous lui n'est pas encore là, et rien ne le dit ailleurs : il vole au-dessus de la mer.
        let Some(ici) = connu.or_else(|| plafonds.contains_key(&numero).then_some(0.0)) else {
            ecarts.insert(numero, 0.0);
            continue;
        };
        let (cap, m) = (ex.cap(numero).unwrap_or(0.0), ex.mouvement(numero).unwrap_or_default());
        let haut = |c: Patrouille| (0..48).filter_map(|i| altitude(c.point(i as f32 / 48.0))).reduce(f32::max);
        let lache = tireur.and_then(|t| plafonds.get(&t).copied());
        let plafond = plafonds.entry(numero).or_insert_with(|| {
            lache.unwrap_or_else(|| Plafond::a(vol::au_dessus(e, cap, m.vitesse, altitude).unwrap_or(ici)))
        });
        let voulue = match voie {
            Voie::Circuit(c) => haut(c).map(|z| plafond.vers(z, vol::ANTICIPATION / 2.0)),
            Voie::Devant => vol::montee(plafond, e, cap, m.vitesse, altitude),
        };
        plafond.avancer(voulue.unwrap_or(0.0), dt);
        let assise = connu.map_or(ici, |z| vol::assise(e, h, z, altitude));
        ecarts.insert(numero, vol::ecart(plafond.altitude, (ici, assise), h));
    }
    // Plateformes sous voile : du plafond de l'avion le plus proche au sol.
    for p in &state.0.plateformes {
        vus.insert(p.numero);
        let Some(ici) = terrain.altitude(ex.position(p.numero).unwrap_or(p.pos)) else { continue };
        let depart = state
            .0
            .aeronefs
            .iter()
            .filter(|a| a.pos.distance(p.pos) < 500.0)
            .min_by(|a, b| a.pos.distance(p.pos).total_cmp(&b.pos.distance(p.pos)))
            .and_then(|a| plafonds.get(&a.numero))
            // Une charge ne part pas de sous le sol, et ne remonte jamais.
            .map_or(Plafond::a(ici), |z| Plafond { altitude: z.altitude.max(ici), vz: z.vz.min(0.0) });
        let plafond = plafonds.entry(p.numero).or_insert(depart);
        plafond.avancer(plafond.vers(ici, 0.0), dt);
        ecarts.insert(p.numero, vol::ecart(plafond.altitude, (ici, ici), ex.hauteur(p.numero).unwrap_or(0.0)));
    }
    ecarts.retain(|n, _| vus.contains(n));
    plafonds.retain(|n, _| vus.contains(n));
}

/// Route dont on prend le relief le plus haut.
#[derive(Clone, Copy)]
pub(super) enum Voie {
    /// Le circuit d'une patrouille, en entier.
    Circuit(Patrouille),
    /// Devant lui, sur sa route des secondes qui viennent.
    Devant,
}

/// Bords des tiles entre `bas` et `haut` : l'origine est au centre de sa tile, les bords tombent sur ±500 + k × 1 000.
fn grille(bas: Vec2, haut: Vec2, gizmos: &mut Gizmos) {
    let teinte = Color::srgb(0.2, 0.24, 0.2);
    let premier = |x: f32| ((x + 500.0) / 1000.0).floor() * 1000.0 - 500.0;
    let mut x = premier(bas.x);
    while x <= haut.x {
        gizmos.line(Vec3::new(x, bas.y, 0.0), Vec3::new(x, haut.y, 0.0), teinte);
        x += 1000.0;
    }
    let mut y = premier(bas.y);
    while y <= haut.y {
        gizmos.line(Vec3::new(bas.x, y, 0.0), Vec3::new(haut.x, y, 0.0), teinte);
        y += 1000.0;
    }
}

/// La caméra du monde : sa place et ce qu'elle embrasse.
type Regard<'w, 's> = Query<'w, 's, (&'static Transform, &'static Projection), With<CameraPrincipale>>;

/// Grille des tiles, zombies et unités, en traits posés au sol.
#[allow(clippy::too_many_arguments)]
pub(super) fn dessiner(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    (fenetres, cameras): (Query<&Window>, Regard),
    (temps, jeu, acces): (Res<Time>, Res<TempsDuJeu>, Res<crate::accessibilite::Accessibilite>),
    (terrain, houle): (Res<Terrain>, Res<Houle>),
    mut horloge: Local<HorlogeZombies>,
    ex: Res<Extrapolees>,
    vehicules: Res<crate::vehicules::VehiculesRes>,
    (mut poses, roulages): (ResMut<crate::vehicules::PosesVehicules>, Res<roulages::Roulages>),
    (foule, mut zombies3d): (Res<crate::foule::FouleRes>, ResMut<crate::foule::PosesZombies>),
    (mut gizmos, mut jets): (Gizmos, ResMut<jets::Jets>),
    (mode, calques, sommets, plateformes): (
        Res<Mode>,
        Res<crate::calques::Calques>,
        Res<crate::constructions::sommets::Sommets>,
        Option<Res<crate::constructions::PlateformesPosees>>,
    ),
    (fantassins, mut poses_fantassins): (
        Res<crate::fantassins::FantassinsRes>,
        ResMut<crate::fantassins::PosesFantassins>,
    ),
) {
    // Véhicules, aéronefs, fantassins et zombies à poser avec leurs modèles : aucun si on ne
    // dessine pas.
    poses.0.clear();
    poses_fantassins.0.clear();
    zombies3d.vider();
    jets.vider();
    let maintenant = temps.elapsed_secs();
    let Extrapolees { unites, aeronefs, .. } = &*ex;
    if state.0.zombies.tick != horloge.tick {
        *horloge = HorlogeZombies { tick: state.0.zombies.tick, recu: jeu.0 };
    }
    // Ticks écoulés depuis le dernier message, en temps du jeu : les zombies avancent à
    // l'estime entre deux états.
    let dt = (jeu.0 - horloge.recu) * TICKS_PER_SECOND as f32;
    let Some(v) = &vue.0 else { return };
    if globe.actif() {
        return;
    }
    let Ok(f) = fenetres.single() else { return };
    // De près, sur le relief ; de loin, sur la carte.
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    // Grille des tiles : un carré autour du point visé, assez grand pour l'écran.
    let demi = Vec2::new(f.width(), f.height()).max_element() * v.echelle;
    let c = v.monde(v.centre);
    let (bas, haut) = (Vec2::new(c[0], c[1]) - demi, Vec2::new(c[0], c[1]) + demi);
    if v.echelle < 15.0 && relief.is_none() {
        grille(bas, haut, &mut gizmos);
    }
    // L'éditeur dessine ce qu'il édite, pas ce que simule le serveur.
    if *mode == Mode::Editeur {
        return;
    }
    let mut modeles = Modeles {
        vehicules: &vehicules,
        poses: &mut poses.0,
        fantassins: &fantassins,
        poses_fantassins: &mut poses_fantassins.0,
        jets: &mut jets,
    };
    // En mode cinéma, rien ne dit ce qui est choisi.
    let vide = SelectionRes::default();
    let sel = if calques.film() { &vide } else { &*sel };
    // Heure du serveur (s), sans la gigue du réseau : les projectiles avancent image par image.
    let serveur = ex.horloge.maintenant(jeu.0).unwrap_or(crate::extrapolation::secondes(state.0.tick_unites));
    let a_terre = super::unites::Unites {
        v,
        relief,
        state: &state.0,
        extrapolation: &unites.extrapolation,
        sel,
        roulages: &roulages,
        cercles: calques.montre(crate::calques::Couche::Cercles),
        calme: acces.epilepsie,
    };
    chronometrer!("app::dessin : unités", a_terre.dessiner(serveur, &mut modeles, &mut gizmos));
    dessiner_navires((v, relief, &houle), &state.0, &unites.extrapolation, sel, &mut modeles, &mut gizmos);
    super::epaves::dessiner(v, relief, &state.0, &mut modeles);
    let hauteurs = |n: u32| ex.hauteur(n);
    dessiner_munitions(v, relief, &state.0, &aeronefs.0.extrapolation, &hauteurs, sel, &mut modeles, &mut gizmos);
    modeles.jets.retomber(jeu.0, &|p| sol(v, relief, p));
    dessiner_aeronefs(
        (v, relief, &houle),
        &state.0,
        (&aeronefs.0.extrapolation, &unites.extrapolation),
        &ex,
        (sel, calques.montre(crate::calques::Couche::Cercles)),
        maintenant,
        modeles,
        &mut gizmos,
    );

    let poses = plateformes.filter(|_| relief.is_some());
    let personnages = (&*fantassins, &mut poses_fantassins.0);
    super::voiles::dessiner(v, relief, &state.0, &ex, poses.as_deref(), personnages, &mut gizmos);
    if v.echelle > ECHELLE_FOULE {
        return;
    }
    // Disque de 1 km : au-delà, pas de zombies individuels ; sur la carte seulement (au sol,
    // tracé au niveau de la mer, il ne se voyait que sur l'eau, comme un trait parasite).
    if relief.is_none() {
        gizmos.circle(Isometry3d::from_translation(Vec3::new(c[0], c[1], 0.0)), 1000.0, Color::srgb(0.3, 0.3, 0.25));
    }
    let Ok((oeil, projection)) = cameras.single() else { return };
    let autour = super::zombies::Zombies {
        v,
        relief,
        state: &state.0,
        sommets: &sommets,
        foule: &foule,
        champ: projection.compute_frustum(&GlobalTransform::from(*oeil)),
        cercles: calques.montre(crate::calques::Couche::Cercles),
    };
    chronometrer!("app::dessin : zombies", autour.dessiner(dt, maintenant, &mut zombies3d, &mut gizmos));
}

/// Tirs : le projectile file à la vitesse de sa munition, de la bouche de l'arme au point visé,
/// en un trait lumineux de la longueur qu'il parcourt en [`TRAINEE`] s, comme un traceur vu à
/// l'œil ; roquettes et missiles laissent une traînée de fumée ; l'eau d'une lance, au bout de ses tuyaux, et le
/// carburant d'un lance-flammes coulent en jets ([`jets`]). Le tir indirect n'en a pas : ses obus en vol sont dessinés
/// (`dessiner_munitions`). `pt` : un point au sol dans le repère du rendu ; `tours` : on tire aussi d'en haut ;
/// `canons` : d'où l'on tire baissé ou d'un véhicule, et le canon au-dessus des pieds ou des roues (m) ; `serveur` :
/// l'heure du serveur (s) ; `calme` : le mode épilepsie.
pub(super) fn dessiner_tirs(
    state: &ClientState,
    serveur: f64,
    (pt, tours, canons): (&impl Fn(Pos) -> Vec3, &crate::postes::Tours, &[(Pos, Vec3)]),
    (jets, calme): (&mut jets::Jets, bool),
    gizmos: &mut Gizmos,
) {
    let doux = if calme { 0.4 } else { 1.0 };
    // La bouche de l'arme qui tire `t` vers `vers` ; `haute` : sur un véhicule, ou à l'épaule.
    let bouche = |t: &beta1_common::protocol::TirVue, vers: Vec3, haute: bool| {
        let de = pt(t.de);
        let canon = || canons.iter().find(|(p, _)| p.distance(t.de) < 0.5).map(|(_, h)| de + *h);
        if t.hauteur > 0 {
            // Arme de bord d'un navire ou d'un aéronef (de sa porte), du bord où elle tire.
            let affut = crate::soutes::affut(state, t).unwrap_or(PORTE);
            let bord = (vers - de).truncate().normalize_or_zero() * affut.x;
            de + bord.extend(f32::from(t.hauteur) + affut.y)
        } else {
            let hauteur = if haute { HAUTEUR_TOURELLE } else { HAUTEUR_EPAULE };
            canon().unwrap_or_else(|| de + Vec3::Z * (tours.hauteur(t.de) + hauteur))
        }
    };
    jets::tuyaux(state, &|p| pt(p) + Vec3::Z * TRACES, gizmos);
    jets.couler(state, serveur, |t, vers| bouche(t, vers, false), pt);
    let avant = jets.relever(state.tick_unites);
    for (t, recu) in &state.tirs {
        let Some(c) = state.catalogue.as_ref() else { break };
        let (Some(arme), Some(m)) = (c.armes().get(usize::from(t.arme)), crate::state::munition_tir(c, t)) else {
            continue;
        };
        if arme.indirect.is_some() || m.vitesse <= 0.0 || jets::Jets::dessine(arme, m) {
            continue;
        }
        let obus = m.rayon_effet > 0.0;
        let vers = pt(t.vers()) + Vec3::Z * if obus { 0.3 } else { HAUTEUR_CIBLE };
        let depart = bouche(t, vers, obus || arme.tourelle);
        let longueur = depart.distance(vers);
        if longueur < 0.5 {
            continue;
        }
        if *recu > avant {
            let (bouche, touche) = (depart - pt(t.de), vers - pt(t.vers()));
            jets.tirer(jets::Tire { tir: t, arme, munition: m, bouche, touche }, serveur, pt);
        }
        let dir = (vers - depart) / longueur;
        // Chemin parcouru depuis le départ du coup, à l'heure du serveur.
        let age = ((serveur - crate::extrapolation::secondes(*recu)) as f32).max(0.0);
        let tete = age * m.vitesse;
        let trainee = (m.vitesse * TRAINEE).clamp(1.5, 40.0);
        if tete - trainee > longueur {
            continue;
        }
        let (queue, tete) = ((tete - trainee).clamp(0.0, longueur), tete.min(longueur));
        let couleur = if obus { Color::srgba(1.0, 0.62, 0.25, doux) } else { Color::srgba(1.0, 0.86, 0.55, doux) };
        gizmos.line(depart + dir * queue, depart + dir * tete, couleur);
        if m.vitesse < FUMEE_SOUS {
            gizmos.line(depart, depart + dir * queue, Color::srgba(0.75, 0.75, 0.72, 0.3 * doux));
        }
    }
}

/// Durée dont un traceur montre le chemin derrière lui (s) : la trace d'un projectile à l'œil.
pub(super) const TRAINEE: f32 = 0.025;

/// Hauteur d'où tire un véhicule (m) : son arme de bord.
pub(super) const HAUTEUR_TOURELLE: f32 = 2.2;

/// Hauteur d'où tire un fantassin (m) : l'épaule.
pub(super) const HAUTEUR_EPAULE: f32 = 1.4;

/// Hauteur visée sur un zombie (m) : le torse.
pub(super) const HAUTEUR_CIBLE: f32 = 1.1;

/// Sous cette vitesse (m/s), le projectile est une roquette ou un missile : traînée de fumée.
pub(super) const FUMEE_SOUS: f32 = 400.0;

/// Horloge des aéronefs : comme celle des unités, avec l'extrapolation des aéronefs.
pub(super) struct HorlogeAeronefs(pub(super) HorlogeUnites);

/// Positions extrapolées des unités, des aéronefs et des trains, à chaque image : celles du
/// dessin, que suit aussi la caméra (sans à-coups entre deux états).
#[derive(Resource, Default)]
pub(crate) struct Extrapolees {
    pub(super) unites: HorlogeUnites,
    pub(super) aeronefs: HorlogeAeronefs,
    pub(super) trains: Attelages,
    /// Horloge du serveur : l'âge des états sans la gigue du réseau.
    pub(super) horloge: crate::extrapolation::HorlogeServeur,
    /// Écart dessiné des aéronefs, des munitions et des plateformes à leur hauteur au-dessus du
    /// sol (m) : ils volent au-dessus de leur plafond, pas du sol sous eux ([`crate::vol`]).
    pub(super) ecarts: BTreeMap<u32, f32>,
    /// Plafond de chacun.
    pub(super) plafonds: BTreeMap<u32, Plafond>,
}

impl Extrapolees {
    /// Heure du serveur (s depuis le tick 0), sans la gigue du réseau, au temps du jeu `jeu`.
    pub(crate) fn heure_serveur(&self, jeu: f32) -> Option<f64> {
        self.horloge.maintenant(jeu)
    }

    /// Position dessinée d'une unité, d'un navire ou d'un aéronef ; le milieu d'un train.
    pub(crate) fn position(&self, numero: u32) -> Option<Pos> {
        let vole = || self.aeronefs.0.extrapolation.position(numero);
        self.unites.extrapolation.position(numero).or_else(vole).or_else(|| self.trains.0.milieu(numero))
    }

    /// Position dessinée de l'attelage `k` du train `numero`, depuis la tête.
    pub(crate) fn attelage(&self, numero: u32, k: u8) -> Option<Pos> {
        self.trains.0.position((numero, k))
    }

    /// Cap dessiné d'une unité ou d'un navire (radians depuis l'est).
    pub(crate) fn cap(&self, numero: u32) -> Option<f32> {
        self.unites.extrapolation.cap(numero)
    }

    /// Mouvement d'une unité ou d'un navire : vitesse (m/s), virage.
    pub(crate) fn mouvement(&self, numero: u32) -> Option<crate::extrapolation::Mouvement> {
        self.unites.extrapolation.mouvement(numero)
    }

    /// Hauteur dessinée au-dessus du sol sous lui (m) de ce qui est en l'air : aéronef, munition, charge sous voile.
    pub(crate) fn hauteur(&self, numero: u32) -> Option<f32> {
        let h = self.aeronefs.0.extrapolation.hauteur(numero)?;
        Some(h + self.ecarts.get(&numero).copied().unwrap_or(0.0))
    }

    /// Mouvement dessiné d'un aéronef : il monte et descend aussi avec son plafond.
    fn vol(&self, numero: u32) -> crate::extrapolation::Mouvement {
        let ex = &self.aeronefs.0.extrapolation;
        let mut m = ex.mouvement(numero).unwrap_or_default();
        let part = vol::raccord(ex.hauteur(numero).unwrap_or(0.0));
        m.vz += self.plafonds.get(&numero).map_or(0.0, |p| p.vz * part);
        m
    }
}

/// Attelages des trains, extrapolés à la même heure que les unités.
pub(super) struct Attelages(pub(super) crate::extrapolation::Extrapolation<crate::extrapolation::Attelage>);

impl Default for Attelages {
    fn default() -> Self {
        Attelages(crate::extrapolation::Extrapolation::trains())
    }
}

impl Default for HorlogeAeronefs {
    fn default() -> Self {
        HorlogeAeronefs(HorlogeUnites { extrapolation: crate::extrapolation::Extrapolation::aeronefs(), tick: 0 })
    }
}

/// Modèles des véhicules, des aéronefs et des fantassins : prêts ou non, et poses à remplir
/// pour `vehicules` et `fantassins` ; jets d'eau et de flammes, largages.
pub(super) struct Modeles<'a> {
    pub(super) vehicules: &'a crate::vehicules::VehiculesRes,
    pub(super) poses: &'a mut Vec<crate::vehicules::PoseVehicule>,
    pub(super) fantassins: &'a crate::fantassins::FantassinsRes,
    pub(super) poses_fantassins: &'a mut Vec<crate::fantassins::PoseFantassin>,
    pub(super) jets: &'a mut jets::Jets,
}

/// Modèle d'un type (unité, aéronef, construction) d'après l'affichage reçu du serveur.
pub fn modele_de(state: &ClientState, genre: beta1_common::affichage::GenreModele, id: Option<&str>) -> Option<String> {
    state.affichage.as_ref()?.modele(genre, id?).map(str::to_owned)
}

/// Le modèle d'un type d'unité, par son indice au catalogue.
pub(super) fn modele_unite(state: &ClientState, genre: u16) -> Option<&str> {
    let t = state.catalogue.as_ref()?.unites().get(usize::from(genre))?;
    state.affichage.as_ref()?.modele(beta1_common::affichage::GenreModele::Unite, &t.id)
}

/// Navires : leur modèle sur l'eau s'il est prêt (posé par `vehicules`), sinon une coque en
/// traits à leurs dimensions ; sur la carte, la coque à plat. Ils montent et penchent avec la
/// houle. Choisis : un cercle, le trait vers leur but ; échoués, une coque cuivre.
pub(super) fn dessiner_navires(
    (v, relief, houle): (&Vue, Option<&Terrain>, &Houle),
    state: &ClientState,
    extrapolation: &crate::extrapolation::Extrapolation,
    sel: &SelectionRes,
    modeles: &mut Modeles,
    gizmos: &mut Gizmos,
) {
    let jaune = crate::charte::PAPIER;
    for n in &state.navires {
        let p = extrapolation.position(n.numero).unwrap_or(n.pos);
        let cap = extrapolation.cap(n.numero).unwrap_or(cap_radians(n.cap));
        let type_ = state.catalogue.as_ref().and_then(|cat| cat.navires().get(usize::from(n.genre)));
        let (longueur, largeur) = type_.map_or((20.0, 6.0), |t| (t.longueur, t.largeur));
        // À flot : au niveau de la mer dessinée, ou sur l'estran couvert où il est.
        let pied = pied(v, relief, p);
        let flot = match relief {
            Some(_) => houle.flotter(pied.truncate(), cap, [longueur, largeur]),
            None => Flottement::PLAT,
        };
        let c = sol(v, relief, p) + Vec3::Z * flot.monte;
        let modele = modele_de(state, beta1_common::affichage::GenreModele::Navire, type_.map(|t| t.id.as_str()))
            .filter(|m| relief.is_some() && modeles.vehicules.a_modele(m));
        if let Some(modele) = modele {
            let gite = type_.and_then(|t| crate::coques::gite(t, n.perte)).unwrap_or(0.0);
            modeles.poses.push(crate::vehicules::PoseVehicule {
                penche: flot.penche * Quat::from_axis_angle(Vec3::new(cap.cos(), cap.sin(), 0.0), gite),
                ..crate::vehicules::PoseVehicule::new(n.numero, modele, pied + Vec3::Z * flot.monte, cap)
            });
        } else {
            let coque = crate::coques::trace(c, cap, [longueur / 2.0, largeur / 2.0]);
            let trait_ = if n.echoue || crate::coques::avarie(n) { crate::charte::CUIVRE } else { crate::charte::AMI };
            gizmos.linestrip(coque, trait_);
        }
        if sel.selection.0.contains(&n.numero) {
            let r = crate::selection::rayon_navire(state.catalogue.as_ref(), n.genre);
            gizmos.circle(Isometry3d::from_translation(c), r * 1.1, jaune).resolution(32);
            // Sa route si elle est connue, sinon tout droit vers son but.
            let route = state.itineraires.get(&n.numero).and_then(|i| i.restant(n.pos));
            let trace: Vec<Vec3> = match (&route, n.but) {
                (Some(r), _) => r.trace.iter().skip(1).map(|&p| sol(v, relief, p)).collect(),
                (None, Some(b)) => vec![sol(v, relief, b)],
                (None, None) => Vec::new(),
            };
            if let Some(&b) = trace.last() {
                liseres::suite(gizmos, v, std::iter::once(c).chain(trace.iter().copied()), liseres::vers_but());
                gizmos.circle(Isometry3d::from_translation(b), 6.0_f32.max(5.0 * v.echelle), jaune).resolution(16);
            }
        }
    }
}

/// Demi-contour d'un avion en traits (m : vers l'avant, vers la gauche), du nez
/// à l'axe de la tuyère ; l'autre moitié en miroir.
pub(super) const AVION: [(f32, f32); 7] =
    [(7.5, 0.0), (1.5, 0.9), (-4.8, 5.4), (-6.2, 5.4), (-6.2, 0.8), (-7.3, 0.6), (-7.3, 0.0)];

/// Un aéronef sans modèle, en traits.
struct Silhouette {
    /// Son centre, et ses axes : devant, à gauche.
    centre: Vec3,
    avant: Vec3,
    cote: Vec3,
    /// Fois sa taille.
    k: f32,
    couleur: Color,
}

impl Silhouette {
    /// Point à `x` m devant et `y` m à gauche.
    fn point(&self, x: f32, y: f32) -> Vec3 {
        self.centre + (self.avant * x + self.cote * y) * self.k
    }

    /// Avion : aile delta et plans canard (silhouette du Rafale, 15 m × 11 m), dérive.
    fn avion(&self, gizmos: &mut Gizmos) {
        let droite = AVION.iter().rev().map(|&(x, y)| self.point(x, -y));
        gizmos.linestrip(AVION.iter().map(|&(x, y)| self.point(x, y)).chain(droite), self.couleur);
        for s in [1.0, -1.0] {
            gizmos.line(self.point(2.8, 0.8 * s), self.point(1.6, 2.6 * s), self.couleur);
        }
        gizmos.line(self.point(-5.0, 0.0), self.point(-7.2, 0.0) + Vec3::Z * 2.6 * self.k, self.couleur);
    }

    /// Hélicoptère : son rotor a `r` m de rayon, une pale à l'`angle` (rad).
    fn helicoptere(&self, r: f32, angle: f32, gizmos: &mut Gizmos) {
        use std::f32::consts::FRAC_PI_2;
        // Fuselage : de 7 m devant à 6 m derrière le mât, 3,2 m de large ; poutre jusqu'à 15 m.
        let contour = [(7.0, 0.0), (0.0, 1.6), (-6.0, 0.0), (0.0, -1.6), (7.0, 0.0)];
        gizmos.linestrip(contour.map(|(x, y)| self.point(x, y)), self.couleur);
        let queue = self.point(-15.0, 0.0);
        gizmos.line(self.point(-6.0, 0.0), queue, self.couleur);
        gizmos.line(queue - Vec3::Z * 1.2 * self.k, queue + Vec3::Z * 1.8 * self.k, self.couleur);
        // Rotor : disque et quatre pales.
        let rotor = self.centre + Vec3::Z * 0.5 * self.k;
        gizmos.circle(Isometry3d::from_translation(rotor), r, Color::srgba(0.93, 0.89, 0.82, 0.25)).resolution(24);
        for q in 0..2 {
            let t = angle + q as f32 * FRAC_PI_2;
            let d = Vec3::new(t.cos(), t.sin(), 0.0) * r;
            gizmos.line(rotor - d, rotor + d, crate::charte::PAPIER);
        }
    }
}

/// Un aéronef choisi, en `c` : son cercle de rayon `r`, et où il va, le pont d'un navire ou son point de poser.
fn aeronef_choisi(
    (v, relief, state): (&Vue, Option<&Terrain>, &ClientState),
    extrapolation: &crate::extrapolation::Extrapolation,
    a: &beta1_common::protocol::AeronefVue,
    (c, cote, r): (Vec3, Vec3, f32),
    gizmos: &mut Gizmos,
) {
    let jaune = crate::charte::PAPIER;
    gizmos.circle(Isometry3d::from_translation(c), r * 1.4, jaune).resolution(24);
    // En route vers le pont d'un navire : un trait jusqu'à lui.
    let navire = a.pont.filter(|_| a.phase != beta1_common::protocol::PhaseVol::Pose);
    if let Some(n) = navire.and_then(|n| state.navires.iter().find(|x| x.numero == n)) {
        let q = sol(v, relief, extrapolation.position(n.numero).unwrap_or(n.pos));
        liseres::trait_(gizmos, v, c, q, liseres::vers_but());
    }
    if let Some(b) = a.but {
        let b = sol(v, relief, b);
        liseres::trait_(gizmos, v, c, b, liseres::vers_but());
        gizmos.circle(Isometry3d::from_translation(b), r, jaune).resolution(16);
        gizmos.line(b - cote * r * 0.5, b + cote * r * 0.5, jaune);
    }
}

/// Au-dessus du pont d'un navire, hauteur (m) où un aéronef cesse de bouger avec lui.
const QUITTE_LE_PONT: f32 = 15.0;

/// Où la houle porte l'aéronef `a`, en `p` à `h` m de la mer, posé sur le pont d'un navire ou juste au-dessus, et son
/// inclinaison ; `navires` : où ils sont.
fn sur_le_pont(
    (v, relief, houle): (&Vue, Option<&Terrain>, &Houle),
    (state, navires): (&ClientState, &crate::extrapolation::Extrapolation),
    a: &beta1_common::protocol::AeronefVue,
    (p, h): (Vec3, f32),
) -> Option<(Vec3, Quat)> {
    use beta1_common::protocol::PhaseVol;
    let n = a.pont.and_then(|n| state.navires.iter().find(|x| x.numero == n))?;
    let t = state.catalogue.as_ref()?.navires().get(usize::from(n.genre))?;
    let milieu = pied(v, relief, navires.position(n.numero).unwrap_or(n.pos));
    if p.distance(milieu) > t.longueur {
        return None;
    }
    let part = match a.phase {
        PhaseVol::Pose | PhaseVol::Roulage | PhaseVol::Taxi => 1.0,
        _ => 1.0 - lisse(0.0, QUITTE_LE_PONT, h - t.pont.as_ref()?.hauteur),
    };
    let cap = navires.cap(n.numero).unwrap_or(cap_radians(n.cap));
    Some(houle.flotter(milieu.truncate(), cap, [t.longueur, t.largeur]).emporter(milieu, p, part))
}

/// Aéronefs : sur le relief, leur modèle s'il est prêt (posé par `vehicules`) ;
/// sinon en traits : un avion à voilure fixe en aile delta ; un hélicoptère en
/// fuselage, poutre de queue et rotor qui tourne en vol. En vol,
/// leur ombre au sol et un trait jusqu'à elle ; choisis, leur point de poser. `navires` : où
/// sont ceux dont le pont les porte.
#[allow(clippy::too_many_arguments)]
pub(super) fn dessiner_aeronefs(
    (v, relief, houle): (&Vue, Option<&Terrain>, &Houle),
    state: &ClientState,
    (extrapolation, navires): (&crate::extrapolation::Extrapolation, &crate::extrapolation::Extrapolation),
    ex: &Extrapolees,
    (sel, cercles): (&SelectionRes, bool),
    temps: f32,
    mut modeles: Modeles,
    gizmos: &mut Gizmos,
) {
    use beta1_common::protocol::PhaseVol;
    let ombre = Color::srgba(0.0, 0.0, 0.0, 0.4);
    // De loin, une taille minimale à l'écran (le rotor fait 8 m de rayon).
    let k = (PIXELS_AERONEF * v.echelle / crate::selection::RAYON_AERONEF).max(1.0);
    for a in &state.aeronefs {
        let choisi = sel.selection.0.contains(&a.numero);
        let p = extrapolation.position(a.numero).unwrap_or(a.pos);
        let bas = sol(v, relief, p);
        // Sur la carte, le symbole vient de `positions` : ici, le seul trait vers le but.
        if relief.is_none() {
            if let Some(b) = a.but.filter(|_| choisi) {
                liseres::trait_(gizmos, v, bas, sol(v, relief, b), liseres::vers_but());
            }
            continue;
        }
        let h = ex.hauteur(a.numero).unwrap_or(f32::from(a.hauteur) / 10.0);
        let roues = pied(v, relief, p) + Vec3::Z * h;
        let (roues, penche) =
            sur_le_pont((v, relief, houle), (state, navires), a, (roues, h)).unwrap_or((roues, Quat::IDENTITY));
        let c = roues + Vec3::Z * TRACES;
        let cap = extrapolation.cap(a.numero).unwrap_or(cap_radians(a.cap));
        let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
        let r = crate::selection::rayon_aeronef(state.catalogue.as_ref(), a.genre) * k;
        // Un aéronef n'a d'anneau que s'il est à un seul joueur (H-03).
        let joueur = state.verrous.couleur(a.numero).map(crate::joueurs::couleur);
        if let Some(j) = joueur.filter(|_| cercles) {
            gizmos.circle(Isometry3d::new(c, penche), r * 1.1, j).resolution(24);
        }
        let type_ = state.catalogue.as_ref().and_then(|cat| cat.aeronefs().get(usize::from(a.genre)));
        let modele = modele_de(state, beta1_common::affichage::GenreModele::Aeronef, type_.map(|t| t.id.as_str()))
            .filter(|m| modeles.vehicules.a_modele(m));
        if let Some(modele) = modele {
            modeles.poses.push(crate::vehicules::PoseVehicule {
                echelle: k,
                penche,
                vol: Some(crate::vehicules::Vol { phase: a.phase, mouvement: ex.vol(a.numero), hauteur: h }),
                ..crate::vehicules::PoseVehicule::new(a.numero, modele, roues, cap)
            });
        } else {
            let en_panne = a.phase == PhaseVol::Panne || crate::cellules::avarie(a);
            let couleur = if en_panne { crate::charte::CUIVRE } else { joueur.unwrap_or(crate::charte::AMI) };
            let silhouette = Silhouette { centre: c, avant, cote, k, couleur };
            if type_.is_some_and(|t| t.voilure_fixe.is_some()) {
                silhouette.avion(gizmos);
            } else {
                // Ses pales tournent, sauf posé.
                let pose = a.phase == PhaseVol::Pose;
                let angle = if pose { cap + std::f32::consts::FRAC_PI_4 } else { temps * VITESSE_ROTOR };
                silhouette.helicoptere(r, angle, gizmos);
            }
        }
        if let Some(t) = type_ {
            suspendu::dessiner(state, (a, t), (roues, h, cap), &mut modeles, gizmos);
        }
        // Son ombre, sauf posé sur le pont d'un navire : elle serait sur la mer, sous la coque.
        if h > 0.5 && !(a.pont.is_some() && a.phase == PhaseVol::Pose) {
            gizmos.circle(Isometry3d::from_translation(bas), r, ombre).resolution(16);
            gizmos.line(bas, c, ombre);
        }
        if choisi {
            aeronef_choisi((v, relief, state), extrapolation, a, (c, cote, r), gizmos);
        }
    }
}

/// Moitié de la longueur d'une munition en vol à l'écran, au moins (pixels).
const PIXELS_MUNITION: f32 = 4.0;
/// Moitié de la longueur d'une munition dessinée en traits (m) : une bombe.
const DEMI_MUNITION: f32 = 1.65;

/// Axe d'une munition en vol, d'après son mouvement : un obus se lève au départ, puis pique.
/// `None` tant qu'on ne l'a pas vue avancer.
fn axe_munition(cap: f32, m: crate::extrapolation::Mouvement) -> Option<Vec3> {
    let v = Vec3::new(cap.cos() * m.vitesse, cap.sin() * m.vitesse, m.vz);
    (v.length() > 1.0).then(|| v.normalize())
}

/// Munitions en vol (bombes, obus, roquettes, missiles) : corps pointé sur sa trajectoire
/// ([`axe_munition`]), à défaut vers le point d'impact, ailettes, ombre au sol ; choisie ou
/// tirée par un aéronef choisi : un cercle et la ligne jusqu'au point d'impact, où le souffle
/// est tracé. Un largage d'eau ou de retardant est un rideau, et trace ce qu'il mouille (A-06).
#[allow(clippy::too_many_arguments)]
pub(super) fn dessiner_munitions(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    extrapolation: &crate::extrapolation::Extrapolation,
    hauteurs: &dyn Fn(u32) -> Option<f32>,
    sel: &SelectionRes,
    modeles: &mut Modeles,
    gizmos: &mut Gizmos,
) {
    let couleur = crate::charte::CUIVRE;
    let jaune = crate::charte::PAPIER;
    let ombre = Color::srgba(0.0, 0.0, 0.0, 0.4);
    for m in &state.munitions {
        let p = extrapolation.position(m.numero).unwrap_or(m.pos);
        let bas = sol(v, relief, p);
        let h = if relief.is_some() { hauteurs(m.numero).unwrap_or(f32::from(m.hauteur) / 10.0) } else { 0.0 };
        let c = bas + Vec3::Z * h;
        let impact = sol(v, relief, m.but);
        let bombe = state.catalogue.as_ref().and_then(|cat| cat.bombes().get(usize::from(m.bombe)));
        let choisie = sel.selection.0.contains(&m.numero) || sel.selection.0.contains(&m.tireur);
        // Ouverte, une fusée éclairante descend sous sa voile (A-11).
        if let Some(f) = crate::fusees::ouverte(state.catalogue.as_ref(), m) {
            crate::fusees::voile(gizmos, c, (PIXELS_MUNITION * v.echelle / DEMI_MUNITION).max(1.0));
            if choisie {
                gizmos.circle(Isometry3d::from_translation(impact), f.rayon, jaune).resolution(64);
            }
            continue;
        }
        // Axe : sa trajectoire, à défaut vers le point d'impact ; à plat sur la carte.
        let cap = extrapolation.cap(m.numero).unwrap_or(cap_radians(m.cap));
        let vers = if relief.is_some() { impact - c } else { Vec3::new(impact.x - c.x, impact.y - c.y, 0.0) };
        let avant = extrapolation
            .mouvement(m.numero)
            .filter(|_| relief.is_some())
            .and_then(|x| axe_munition(cap, x))
            .or_else(|| vers.try_normalize())
            .unwrap_or(Vec3::new(cap.cos(), cap.sin(), 0.0));
        let cote = Vec3::new(-avant.y, avant.x, 0.0).try_normalize().unwrap_or(Vec3::X);
        let dessus = avant.cross(cote).normalize_or_zero();
        // Sur le relief : le modèle de la munition (nommée comme elle au catalogue des
        // bombes), orienté sur sa trajectoire ; sinon, ou en attendant, en traits.
        let modele = bombe.map(|b| b.id.clone()).filter(|id| relief.is_some() && modeles.vehicules.a_modele(id));
        // De loin, une taille minimale à l'écran : `r`, la moitié de sa longueur dessinée (m).
        let demi = modele.as_deref().and_then(|id| modeles.vehicules.demi_longueur(id)).filter(|&d| d > 0.0);
        let demi = demi.unwrap_or(DEMI_MUNITION);
        let r = demi.max(PIXELS_MUNITION * v.echelle);
        let k = r / demi;
        let eau = bombe.and_then(|b| b.eau);
        match (eau, modele) {
            (Some(e), _) if relief.is_some() => modeles.jets.larguer(m, c, h, &e),
            (Some(e), _) => jets::rideau(gizmos, c, (avant, cote), &e.extinction, v.echelle),
            (None, Some(modele)) => modeles.poses.push(crate::vehicules::PoseVehicule {
                echelle: k,
                orientation: Some(Quat::from_mat3(&Mat3::from_cols(avant, cote, dessus))),
                ..crate::vehicules::PoseVehicule::new(m.numero, modele, c, cap)
            }),
            (None, None) => {
                let (nez, queue) = (c + avant * 1.8 * k, c - avant * 1.5 * k);
                gizmos.line(queue, nez, couleur);
                for d in [cote, -cote, dessus, -dessus] {
                    gizmos.line(queue, queue - avant * 0.5 * k + d * 0.6 * k, couleur);
                }
                gizmos.circle(Isometry3d::from_translation(c), 0.5 * k, couleur).resolution(8);
            }
        }
        if h > 0.5 && eau.is_none() {
            gizmos.circle(Isometry3d::from_translation(bas), r, ombre).resolution(12);
            gizmos.line(bas, c, ombre);
        }
        if choisie {
            gizmos.circle(Isometry3d::from_translation(c), 2.5 * r, jaune).resolution(16);
            liseres::trait_(gizmos, v, c, impact, liseres::vers_but());
            // Ce qu'elle mouille ou éclaire, ou sa distance de sécurité : éclats, souffle qui blesse (G-05).
            let leger = state.catalogue.as_ref().and_then(|c| c.sante()).map_or(1.5, |r| r.souffle_leger);
            let eclaire = bombe.and_then(|b| b.fusee).map(|f| f.rayon);
            let effet = eau.map(|e| e.extinction.rayon).or(eclaire).or(bombe.map(|b| b.charge.securite(leger)));
            gizmos.circle(Isometry3d::from_translation(impact), effet.unwrap_or(20.0), couleur).resolution(32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn munition_dans_l_axe_de_sa_trajectoire() {
        let m = |vitesse, vz| crate::extrapolation::Mouvement { vitesse, vz, ..default() };
        // Vers le nord : un obus part nez haut à 45°, puis retombe nez bas.
        let nord = std::f32::consts::FRAC_PI_2;
        let monte = axe_munition(nord, m(200.0, 200.0)).unwrap();
        assert!(monte.distance(Vec3::new(0.0, 0.5f32.sqrt(), 0.5f32.sqrt())) < 1e-4, "{monte:?}");
        assert!(axe_munition(nord, m(200.0, -200.0)).unwrap().z < -0.7);
        // Un seul état reçu : pas d'axe, elle vise le point d'impact.
        assert_eq!(axe_munition(nord, m(0.0, 0.0)), None);
    }
}
