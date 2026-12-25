//! Unités, navires, aéronefs, munitions et plateformes dessinés, à leur position extrapolée.

#[allow(unused_imports)]
use super::*;

/// Rayon de l'anneau aux pieds d'un zombie qui chasse, et d'un soldat qui n'est pas choisi (m).
pub(super) const ANNEAU_PIEDS: f32 = 0.6;

/// Rayon affiché d'un zombie : au moins 0,4 m, au moins 1 pixel.
pub(super) const RAYON_ZOMBIE: f32 = 0.4;

pub(super) const PIXELS_ZOMBIE: f32 = 1.0;

/// Au-delà de cette échelle (m par pixel), plus de zombies individuels : la densité partout.
pub(super) const ECHELLE_FOULE: f32 = 5.0;

/// Mitrailleuse de sabord d'un hélicoptère : à cette distance de son axe et à cette hauteur
/// au-dessus de ses roues (m), celles du NH90.
pub(super) const PORTE: Vec2 = Vec2::new(2.2, 1.9);

/// Rotation du rotor (rad/s) : assez lente pour se voir.
pub(super) const VITESSE_ROTOR: f32 = 9.0;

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
        aeronefs.0.extrapolation.recevoir_vols(tick, &state.0.aeronefs, &state.0.munitions);
        trains.0.recevoir_trains(tick, &state.0.trains);
        horloge.recevoir(maintenant, tick);
    }
    // Heure du serveur, sans la gigue du réseau ; avant tout état, celle du dernier tick.
    let serveur = horloge.maintenant(maintenant).unwrap_or(tick as f32 / TICKS_PER_SECOND as f32);
    unites.extrapolation.avancer(serveur);
    aeronefs.0.extrapolation.avancer(serveur);
    trains.0.avancer(serveur);
    // Le serveur tient la hauteur au-dessus du sol : dessiné ainsi, un aéronef recopierait
    // chaque bosse du relief. Il vole au-dessus d'une altitude de référence (son plafond),
    // le relief le plus haut de sa route des secondes qui viennent, lissée : il monte avant
    // une crête et redescend doucement après ; en patrouille, le point le plus haut du
    // circuit (altitude fixe). Près du sol, la référence rejoint le sol sous lui : il se pose
    // sur la piste. Munitions et plateformes partent du plafond de qui les lâche.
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
        let Some(ici) = terrain.altitude(e) else {
            ecarts.insert(numero, 0.0);
            continue;
        };
        let voulu = match voie {
            Voie::Circuit(c) => (0..48).filter_map(|i| terrain.altitude(c.point(i as f32 / 48.0))).fold(ici, f32::max),
            Voie::Devant => {
                let cap = ex.cap(numero).unwrap_or(0.0);
                let vitesse = ex.mouvement(numero).map_or(0.0, |m| m.vitesse);
                crate::vol::devant(e, cap, vitesse, |p| terrain.altitude(p)).max(ici)
            }
        };
        let depart = tireur.and_then(|t| plafonds.get(&t).copied()).unwrap_or(voulu);
        let plafond = plafonds.entry(numero).or_insert(depart);
        *plafond = crate::vol::lisser(*plafond, voulu, dt);
        let h = ex.hauteur(numero).unwrap_or(0.0);
        ecarts.insert(numero, crate::vol::ecart(*plafond, ici, h));
    }
    // Plateformes sous voile : du plafond de l'avion le plus proche au sol.
    for p in &state.0.plateformes {
        vus.insert(p.numero);
        let Some(ici) = terrain.altitude(p.pos) else { continue };
        let depart = state
            .0
            .aeronefs
            .iter()
            .filter(|a| a.pos.distance(p.pos) < 500.0)
            .min_by(|a, b| a.pos.distance(p.pos).total_cmp(&b.pos.distance(p.pos)))
            .and_then(|a| plafonds.get(&a.numero).copied())
            .unwrap_or(ici);
        let plafond = plafonds.entry(p.numero).or_insert(depart);
        *plafond = crate::vol::lisser(*plafond, ici, dt);
        ecarts.insert(p.numero, crate::vol::ecart(*plafond, ici, f32::from(p.hauteur) / 10.0));
    }
    ecarts.retain(|n, _| vus.contains(n));
    plafonds.retain(|n, _| vus.contains(n));
}

/// Route dont on prend le relief le plus haut.
#[derive(Clone, Copy)]
pub(super) enum Voie {
    /// Le circuit d'une patrouille, en entier.
    Circuit(beta1_common::protocol::Patrouille),
    /// Devant lui, sur sa route des secondes qui viennent.
    Devant,
}

/// Grille des tiles, zombies et unités, en traits posés au sol.
#[allow(clippy::too_many_arguments)]
pub(super) fn dessiner(
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    fenetres: Query<&Window>,
    (temps, jeu): (Res<Time>, Res<TempsDuJeu>),
    terrain: Res<Terrain>,
    mut horloge: Local<HorlogeZombies>,
    ex: Res<Extrapolees>,
    vehicules: Res<crate::vehicules::VehiculesRes>,
    mut poses: ResMut<crate::vehicules::PosesVehicules>,
    (foule, mut zombies3d): (Res<crate::foule::FouleRes>, ResMut<crate::foule::PosesZombies>),
    mut gizmos: Gizmos,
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
    zombies3d.zombies.clear();
    zombies3d.corps.clear();
    zombies3d.tas.clear();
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
    // Bords des tiles : l'origine est au centre de sa tile, les bords tombent sur ±500 + k × 1 000.
    if v.echelle < 15.0 && relief.is_none() {
        let grille = Color::srgb(0.2, 0.24, 0.2);
        let premier = |x: f32| ((x + 500.0) / 1000.0).floor() * 1000.0 - 500.0;
        let mut x = premier(bas.x);
        while x <= haut.x {
            gizmos.line(Vec3::new(x, bas.y, 0.0), Vec3::new(x, haut.y, 0.0), grille);
            x += 1000.0;
        }
        let mut y = premier(bas.y);
        while y <= haut.y {
            gizmos.line(Vec3::new(bas.x, y, 0.0), Vec3::new(haut.x, y, 0.0), grille);
            y += 1000.0;
        }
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
    };
    // Heure du serveur (s), sans la gigue du réseau : les projectiles avancent image par image.
    let serveur = ex.horloge.maintenant(jeu.0).unwrap_or(state.0.tick_unites as f32 / TICKS_PER_SECOND as f32);
    dessiner_unites(
        v,
        relief,
        &state.0,
        serveur,
        &unites.extrapolation,
        &sel,
        calques.montre(crate::calques::Couche::Cercles),
        &mut modeles,
        &mut gizmos,
    );
    dessiner_navires(v, relief, &state.0, &unites.extrapolation, &sel, &mut modeles, &mut gizmos);
    let hauteurs = |n: u32| ex.hauteur(n);
    dessiner_munitions(v, relief, &state.0, &aeronefs.0.extrapolation, &hauteurs, &sel, &mut modeles, &mut gizmos);
    dessiner_aeronefs(
        v,
        relief,
        &state.0,
        &aeronefs.0.extrapolation,
        &hauteurs,
        &sel,
        maintenant,
        modeles,
        &mut gizmos,
    );

    let modeles_plateformes = relief.is_some() && plateformes.is_some_and(|p| p.modeles);
    dessiner_plateformes(v, relief, &state.0, &ex, modeles_plateformes, &mut gizmos);
    if v.echelle > ECHELLE_FOULE {
        return;
    }
    // Disque de 1 km : au-delà, pas de zombies individuels ; sur la carte seulement (au sol,
    // tracé au niveau de la mer, il ne se voyait que sur l'eau, comme un trait parasite).
    if relief.is_none() {
        gizmos.circle(Isometry3d::from_translation(Vec3::new(c[0], c[1], 0.0)), 1000.0, Color::srgb(0.3, 0.3, 0.25));
    }
    let rayon = RAYON_ZOMBIE.max(PIXELS_ZOMBIE * v.echelle);
    let rouge = crate::charte::ZOMBIE;
    // En chasse : plus vif.
    let orange = crate::charte::CHASSE;
    // Sur le relief, avec les modèles : des zombies en 3D (`foule`), un anneau orange
    // aux pieds de ceux qui chassent ; sinon, des points.
    let en_3d = relief.is_some() && foule.prete();
    if en_3d {
        for (id, p) in foule.corps() {
            zombies3d.corps.push(crate::foule::PoseCorps { id, pieds: sol(v, relief, p) - Vec3::Z * 0.3 });
        }
        poser_tas(v, relief, &state.0, &foule, &mut zombies3d.tas);
    }
    for (n, p, e) in state.0.zombies.suivis(dt) {
        let chasse = e.etat() == beta1_common::protocol::ETAT_CHASSE;
        let pieds = sol(v, relief, p) + Vec3::Z * relief.map_or(0.0, |t| sommets.hauteur(p, |q| t.altitude(q)));
        if en_3d {
            zombies3d.zombies.push(crate::foule::PoseZombie {
                n,
                pieds: pieds - Vec3::Z * 0.3,
                cap: f32::from(e.cap) / 256.0 * std::f32::consts::TAU,
                vitesse: e.vitesse(),
                chasse,
                feu: state.0.feux.get(&p.tile).is_some_and(|f| f.en_feu.contient(crate::feux::case(p.local))),
            });
            if chasse && calques.montre(crate::calques::Couche::Cercles) {
                gizmos.circle(Isometry3d::from_translation(pieds), ANNEAU_PIEDS, orange).resolution(12);
            }
            continue;
        }
        let couleur = if chasse { orange } else { rouge };
        gizmos.circle(Isometry3d::from_translation(pieds), rayon, couleur).resolution(8);
    }
}

/// Tas de corps tenus par le serveur (A-16, module `tas`) : les cases à moins de
/// [`crate::tas::PORTEE`] du point visé, les plus proches d'abord. Les corps tombés
/// sous nos yeux (`foule`) restent où ils sont tombés et sont décomptés de leur case.
pub(super) fn poser_tas(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    foule: &crate::foule::FouleRes,
    poses: &mut Vec<crate::foule::PoseTas>,
) {
    use crate::tas;
    let mut locaux: BTreeMap<(TileId, u16), u16> = BTreeMap::new();
    for (_, p) in foule.corps() {
        if let Some(c) = tas::case_de(p) {
            *locaux.entry((p.tile, c)).or_default() += 1;
        }
    }
    let mut cases: Vec<(f32, TileId, u16, u16)> = Vec::new();
    for (tile, liste) in &state.corps {
        // Tile entière trop loin : rien à voir (demi-diagonale d'une tile, 710 m).
        if (Pos { tile: *tile, local: [0.0, 0.0] }).distance(v.centre) > tas::PORTEE + 710.0 {
            continue;
        }
        for &(case, n) in liste {
            let d = tas::centre(*tile, case).distance(v.centre);
            let n = n.saturating_sub(locaux.get(&(*tile, case)).copied().unwrap_or(0));
            if d <= tas::PORTEE && n > 0 {
                cases.push((d, *tile, case, n));
            }
        }
    }
    cases.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, tile, case, n) in cases {
        for c in tas::generer(tile, case, n) {
            if poses.len() >= tas::MAX_CORPS {
                return;
            }
            let pieds = sol(v, relief, c.pos) + Vec3::Z * (c.hauteur - 0.3);
            poses.push(crate::foule::PoseTas { pieds, cap: c.cap, graine: c.graine });
        }
    }
}

/// Unités (sélection, but, mordues), tirs récents, rectangle de sélection. Un
/// véhicule : sur le relief, son modèle s'il est prêt (posé par `vehicules`) ;
/// sinon un rectangle de 7 × 3 m et un trait vers l'avant. Sur le relief, un anneau
/// bleu au sol sous chaque soldat et véhicule qui n'est pas choisi, comme l'anneau des
/// zombies qui chassent : nos unités se repèrent dans une scène chargée ou par mauvais
/// temps ; choisies, elles ont l'anneau de la sélection, mordues, celui des mordus. Sans
/// `cercles` (calque), il ne reste que celui de la sélection.
#[allow(clippy::too_many_arguments)]
pub(super) fn dessiner_unites(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    serveur: f32,
    extrapolation: &crate::extrapolation::Extrapolation,
    sel: &SelectionRes,
    cercles: bool,
    modeles: &mut Modeles,
    gizmos: &mut Gizmos,
) {
    let pt = |p: Pos| sol(v, relief, p);
    // Trait léger d'une unité choisie (dessinée en `c`) vers son but : son itinéraire réel
    // s'il est connu, sinon tout droit.
    let trait_vers = |gizmos: &mut Gizmos, c: Vec3, u: &beta1_common::protocol::UniteVue, but: Pos| {
        let couleur = Color::srgba(0.93, 0.89, 0.82, 0.3);
        match state.itineraires.get(&u.numero).and_then(|i| i.restant(u.pos)) {
            Some(r) => gizmos.linestrip(std::iter::once(c).chain(r.trace.iter().skip(1).map(|p| pt(*p))), couleur),
            None => gizmos.line(c, pt(but), couleur),
        }
    };
    let rayon = RAYON_UNITE.max(PIXELS_UNITE * v.echelle);
    // Charte : amis en bleu horizon, mordus en cuivre, sélection en papier.
    let vert = crate::charte::AMI;
    let violet = crate::charte::CUIVRE;
    let jaune = crate::charte::PAPIER;
    // De loin, une taille minimale à l'écran pour les véhicules.
    let k = (PIXELS_VEHICULE * v.echelle / crate::selection::RAYON_VEHICULE).max(1.0);
    // Tireurs de la dernière seconde : un fantassin là tire.
    let tirs_recents: Vec<Pos> = state
        .tirs
        .iter()
        .filter(|(_, recu)| state.tick_unites.saturating_sub(*recu) < u64::from(TICKS_PER_SECOND))
        .map(|(t, _)| t.de)
        .collect();
    let tours = crate::postes::Tours::vues(relief, state);
    for u in &state.unites {
        let c = pt(extrapolation.position(u.numero).unwrap_or(u.pos)) + Vec3::Z * tours.hauteur(u.pos);
        // Sur la carte, le symbole (taille fixe à l'écran) vient de `positions` : ici, le
        // seul trait vers le but d'une unité choisie.
        if relief.is_none() {
            if sel.selection.0.contains(&u.numero)
                && let Some(b) = u.but
            {
                trait_vers(gizmos, c, u, b);
            }
            continue;
        }
        if u.vehicule.is_some() {
            let cap = extrapolation.cap(u.numero).unwrap_or(f32::from(u.cap) / 256.0 * std::f32::consts::TAU);
            let id =
                state.catalogue.as_ref().and_then(|cat| cat.unites().get(usize::from(u.genre))).map(|t| t.id.as_str());
            let modele = modele_de(state, beta1_common::affichage::GenreModele::Unite, id)
                .filter(|m| relief.is_some() && modeles.vehicules.a_modele(m));
            match modele {
                Some(modele) => {
                    let tourelle = u.tourelle.map(|t| f32::from(t) / 256.0 * std::f32::consts::TAU);
                    // Artillerie : canon au-dessus de la cabine en route ; pointé vers le coup, haut,
                    // tant qu'elle tire.
                    let artillerie = state.catalogue.as_ref().is_some_and(|cat| crate::state::artillerie(cat, u.genre));
                    let (tourelle, site) = match (artillerie, state.pointages.get(&u.numero)) {
                        (true, Some(&(cap_tir, _))) => (Some(cap_tir), Some(crate::vehicules::SITE_TIR)),
                        (true, None) => (tourelle, Some(crate::vehicules::SITE_ROUTE)),
                        (false, _) => (tourelle, None),
                    };
                    modeles.poses.push(crate::vehicules::PoseVehicule {
                        numero: u.numero,
                        voiture: 0,
                        modele,
                        centre: c,
                        cap,
                        echelle: k,
                        vol: None,
                        tourelle,
                        site,
                        orientation: None,
                    })
                }
                None => {
                    let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
                    let (l, w) = (avant * 3.5 * k, cote * 1.5 * k);
                    gizmos.linestrip([c + l + w, c - l + w, c - l - w, c + l - w, c + l + w], vert);
                    gizmos.line(c, c + l * 1.4, vert);
                }
            }
            let r = crate::selection::RAYON_VEHICULE * k;
            if cercles && !sel.selection.0.contains(&u.numero) {
                gizmos.circle(Isometry3d::from_translation(c), r * 1.15, vert).resolution(20);
            }
            if sel.selection.0.contains(&u.numero) {
                gizmos.circle(Isometry3d::from_translation(c), r * 1.3, jaune).resolution(20);
                if let Some(b) = u.but {
                    trait_vers(gizmos, c, u, b);
                    let b = pt(b);
                    gizmos.rect(Isometry3d::from_translation(b), Vec2::splat(r), jaune);
                }
            }
            continue;
        }
        let mordue = u.drapeaux & beta1_common::protocol::U_MORDUE != 0;
        let couleur = if mordue { violet } else { vert };
        let a = extrapolation.cap(u.numero).unwrap_or(f32::from(u.cap) / 256.0 * std::f32::consts::TAU);
        // Fantassin : son personnage (`fantassins`) s'il est prêt, sinon un cercle et son cap.
        let id = state.catalogue.as_ref().and_then(|cat| cat.unites().get(usize::from(u.genre))).map(|t| t.id.as_str());
        let personnage = modele_de(state, beta1_common::affichage::GenreModele::Unite, id)
            .unwrap_or_else(|| crate::fantassins::DEFAUT.to_owned());
        if modeles.fantassins.a_modele(&personnage) {
            let vitesse = extrapolation.mouvement(u.numero).map_or(0.0, |m| m.vitesse);
            let tire = tirs_recents.iter().any(|p| p.distance(u.pos) < 2.0);
            modeles.poses_fantassins.push(crate::fantassins::PoseFantassin {
                numero: u.numero,
                modele: personnage,
                pieds: c,
                cap: a,
                geste: crate::fantassins::Geste::de(vitesse, tire),
            });
            if !cercles {
                // Le personnage seul.
            } else if mordue {
                gizmos.circle(Isometry3d::from_translation(c), 0.7, couleur).resolution(12);
            } else if !sel.selection.0.contains(&u.numero) {
                // Comme l'anneau d'un zombie qui chasse, en bleu.
                gizmos.circle(Isometry3d::from_translation(c), ANNEAU_PIEDS, vert).resolution(12);
            }
        } else {
            gizmos.circle(Isometry3d::from_translation(c), rayon, couleur).resolution(12);
            gizmos.line(c, c + Vec3::new(a.cos(), a.sin(), 0.0) * rayon * 2.0, couleur);
        }
        if sel.selection.0.contains(&u.numero) {
            gizmos.circle(Isometry3d::from_translation(c), rayon * 1.8, jaune).resolution(16);
            if let Some(b) = u.but {
                trait_vers(gizmos, c, u, b);
                let b = pt(b);
                let x = rayon;
                gizmos.line(b - Vec3::new(x, x, 0.0), b + Vec3::new(x, x, 0.0), jaune);
                gizmos.line(b - Vec3::new(x, -x, 0.0), b + Vec3::new(x, -x, 0.0), jaune);
            }
        }
    }
    dessiner_tirs(state, serveur, (&pt, &tours), gizmos);
}

/// Tirs : le projectile file à la vitesse de sa munition, de la bouche de l'arme au point visé,
/// en un trait lumineux de la longueur qu'il parcourt en [`TRAINEE`] s, comme un traceur vu à
/// l'œil ; roquettes et missiles laissent une traînée de fumée, le lance-flammes un jet, la lance à
/// incendie un jet d'eau. Le tir indirect n'en a pas : ses obus en vol sont dessinés
/// (`dessiner_munitions`). `pt` : un point au sol dans le repère du rendu ; `tours` : on tire aussi d'en haut ;
/// `serveur` : l'heure du serveur (s).
fn dessiner_tirs(
    state: &ClientState,
    serveur: f32,
    (pt, tours): (&impl Fn(Pos) -> Vec3, &crate::postes::Tours),
    gizmos: &mut Gizmos,
) {
    let doux = if crate::accessibilite::epilepsie() { 0.4 } else { 1.0 };
    for (t, recu) in &state.tirs {
        let Some(c) = state.catalogue.as_ref() else { break };
        let (Some(arme), Some(m)) = (c.armes().get(usize::from(t.arme)), crate::state::munition_tir(c, t)) else {
            continue;
        };
        if arme.indirect.is_some() || m.vitesse <= 0.0 {
            continue;
        }
        let obus = m.rayon_effet > 0.0;
        let vers = pt(t.vers()) + Vec3::Z * if obus { 0.3 } else { HAUTEUR_CIBLE };
        let de = pt(t.de);
        let depart = if t.hauteur > 0 {
            // Arme de bord d'un aéronef : de la porte, du bord où il tire.
            let bord = (vers - de).truncate().normalize_or_zero() * PORTE.x;
            de + bord.extend(f32::from(t.hauteur) + PORTE.y)
        } else if obus || arme.tourelle {
            de + Vec3::Z * (tours.hauteur(t.de) + 2.2)
        } else {
            de + Vec3::Z * (tours.hauteur(t.de) + HAUTEUR_EPAULE)
        };
        let longueur = depart.distance(vers);
        if longueur < 0.5 {
            continue;
        }
        let dir = (vers - depart) / longueur;
        // Chemin parcouru depuis le départ du coup, à l'heure du serveur.
        let age = (serveur - *recu as f32 / TICKS_PER_SECOND as f32).max(0.0);
        let tete = age * m.vitesse;
        let trainee = (m.vitesse * TRAINEE).clamp(1.5, 40.0);
        if tete - trainee > longueur {
            continue;
        }
        let (queue, tete) = ((tete - trainee).clamp(0.0, longueur), tete.min(longueur));
        if m.extinction.is_some() {
            jets::jet(gizmos, depart, vers - Vec3::Z * HAUTEUR_CIBLE, tete / longueur);
            continue;
        }
        if m.incendiaire {
            // Un jet, de l'arme à sa tête qui avance.
            gizmos.line(depart, depart + dir * tete, Color::srgba(1.0, 0.45, 0.15, 0.85 * doux));
            continue;
        }
        let couleur = if obus { Color::srgba(1.0, 0.62, 0.25, doux) } else { Color::srgba(1.0, 0.86, 0.55, doux) };
        gizmos.line(depart + dir * queue, depart + dir * tete, couleur);
        if m.vitesse < FUMEE_SOUS {
            gizmos.line(depart, depart + dir * queue, Color::srgba(0.75, 0.75, 0.72, 0.3 * doux));
        }
    }
}

/// Durée dont un traceur montre le chemin derrière lui (s) : la trace d'un projectile à l'œil.
pub(super) const TRAINEE: f32 = 0.025;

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
    /// Plafond lissé de chacun (altitude de référence, m).
    pub(super) plafonds: BTreeMap<u32, f32>,
}

impl Extrapolees {
    /// Heure du serveur (s depuis le tick 0), sans la gigue du réseau, au temps du jeu `jeu`.
    pub(crate) fn heure_serveur(&self, jeu: f32) -> Option<f32> {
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

    /// Hauteur dessinée d'un aéronef ou d'une munition au-dessus du sol sous lui (m).
    pub(crate) fn hauteur(&self, numero: u32) -> Option<f32> {
        let h = self.aeronefs.0.extrapolation.hauteur(numero)?;
        Some(h + self.ecart(numero))
    }

    /// Écart dessiné au-dessus de la hauteur au sol reçue du serveur (m) : celui d'une
    /// plateforme de largage, qui n'est pas extrapolée.
    pub(crate) fn ecart(&self, numero: u32) -> f32 {
        self.ecarts.get(&numero).copied().unwrap_or(0.0)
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
/// pour `vehicules` et `fantassins`.
pub(super) struct Modeles<'a> {
    pub(super) vehicules: &'a crate::vehicules::VehiculesRes,
    pub(super) poses: &'a mut Vec<crate::vehicules::PoseVehicule>,
    pub(super) fantassins: &'a crate::fantassins::FantassinsRes,
    pub(super) poses_fantassins: &'a mut Vec<crate::fantassins::PoseFantassin>,
}

/// Modèle 3D d'un type du catalogue, d'après l'affichage du serveur.
/// Modèle d'un type (unité, aéronef, construction) d'après l'affichage reçu du serveur.
pub fn modele_de(state: &ClientState, genre: beta1_common::affichage::GenreModele, id: Option<&str>) -> Option<String> {
    state.affichage.as_ref()?.modele(genre, id?).map(str::to_owned)
}

/// Navires : leur modèle sur l'eau s'il est prêt (posé par `vehicules`), sinon une coque en
/// traits à leurs dimensions ; sur la carte, la coque à plat. Choisis : un cercle, le trait
/// vers leur but ; échoués, une coque cuivre.
pub(super) fn dessiner_navires(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    extrapolation: &crate::extrapolation::Extrapolation,
    sel: &SelectionRes,
    modeles: &mut Modeles,
    gizmos: &mut Gizmos,
) {
    let jaune = crate::charte::PAPIER;
    for n in &state.navires {
        let p = extrapolation.position(n.numero).unwrap_or(n.pos);
        let cap = extrapolation.cap(n.numero).unwrap_or(f32::from(n.cap) / 256.0 * std::f32::consts::TAU);
        // À flot : au niveau de la mer dessinée, ou sur l'estran couvert où il est.
        let c = sol(v, relief, p);
        let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
        let type_ = state.catalogue.as_ref().and_then(|cat| cat.navires().get(usize::from(n.genre)));
        let (longueur, largeur) = type_.map_or((20.0, 6.0), |t| (t.longueur, t.largeur));
        let modele = modele_de(state, beta1_common::affichage::GenreModele::Navire, type_.map(|t| t.id.as_str()))
            .filter(|m| relief.is_some() && modeles.vehicules.a_modele(m));
        if let Some(modele) = modele {
            modeles.poses.push(crate::vehicules::PoseVehicule {
                numero: n.numero,
                voiture: 0,
                modele,
                centre: c,
                cap,
                echelle: 1.0,
                vol: None,
                tourelle: None,
                site: None,
                orientation: None,
            });
        } else {
            // Coque : étrave en pointe, poupe carrée.
            let (l, b) = (longueur / 2.0, largeur / 2.0);
            let q = |x: f32, y: f32| c + avant * x + cote * y;
            let coque = [q(l, 0.0), q(l * 0.7, b), q(-l, b), q(-l, -b), q(l * 0.7, -b), q(l, 0.0)];
            let trait_ = if n.echoue { crate::charte::CUIVRE } else { crate::charte::AMI };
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
                let trait_ = Color::srgba(0.93, 0.89, 0.82, 0.5);
                gizmos.linestrip(std::iter::once(c).chain(trace.iter().copied()), trait_);
                gizmos.circle(Isometry3d::from_translation(b), 6.0_f32.max(5.0 * v.echelle), jaune).resolution(16);
            }
        }
    }
}

/// Demi-contour d'un avion en traits (m : vers l'avant, vers la gauche), du nez
/// à l'axe de la tuyère ; l'autre moitié en miroir.
pub(super) const AVION: [(f32, f32); 7] =
    [(7.5, 0.0), (1.5, 0.9), (-4.8, 5.4), (-6.2, 5.4), (-6.2, 0.8), (-7.3, 0.6), (-7.3, 0.0)];

/// Aéronefs : sur le relief, leur modèle s'il est prêt (posé par `vehicules`) ;
/// sinon en traits : un avion à voilure fixe en aile delta ; un hélicoptère en
/// fuselage, poutre de queue et rotor qui tourne en vol. En vol,
/// leur ombre au sol et un trait jusqu'à elle ; choisis, leur point de poser.
#[allow(clippy::too_many_arguments)]
pub(super) fn dessiner_aeronefs(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    extrapolation: &crate::extrapolation::Extrapolation,
    hauteurs: &dyn Fn(u32) -> Option<f32>,
    sel: &SelectionRes,
    temps: f32,
    modeles: Modeles,
    gizmos: &mut Gizmos,
) {
    use beta1_common::protocol::PhaseVol;
    use std::f32::consts::{FRAC_PI_2, TAU};
    let couleur = crate::charte::AMI;
    let pales = crate::charte::PAPIER;
    let ombre = Color::srgba(0.0, 0.0, 0.0, 0.4);
    let jaune = crate::charte::PAPIER;
    let panne = crate::charte::CUIVRE;
    // De loin, une taille minimale à l'écran (le rotor fait 8 m de rayon).
    let k = (PIXELS_AERONEF * v.echelle / crate::selection::RAYON_AERONEF).max(1.0);
    for a in &state.aeronefs {
        let p = extrapolation.position(a.numero).unwrap_or(a.pos);
        let bas = sol(v, relief, p);
        // Sur la carte, à plat ; sur le relief, à sa hauteur.
        let h = if relief.is_some() { hauteurs(a.numero).unwrap_or(f32::from(a.hauteur) / 10.0) } else { 0.0 };
        let c = bas + Vec3::Z * h;
        let cap = extrapolation.cap(a.numero).unwrap_or(f32::from(a.cap) / 256.0 * TAU);
        let (avant, cote) = (Vec3::new(cap.cos(), cap.sin(), 0.0), Vec3::new(-cap.sin(), cap.cos(), 0.0));
        let r = crate::selection::RAYON_AERONEF * k;
        let type_ = state.catalogue.as_ref().and_then(|cat| cat.aeronefs().get(usize::from(a.genre)));
        let (id, fixe) = (type_.map(|t| t.id.as_str()), type_.is_some_and(|t| t.voilure_fixe.is_some()));
        // Sur la carte, le symbole vient de `positions` : ici, le seul trait vers le but.
        if relief.is_none() {
            if sel.selection.0.contains(&a.numero)
                && let Some(b) = a.but
            {
                gizmos.line(c, sol(v, relief, b), Color::srgba(0.93, 0.89, 0.82, 0.3));
            }
            continue;
        }
        let modele = modele_de(state, beta1_common::affichage::GenreModele::Aeronef, id)
            .filter(|m| modeles.vehicules.a_modele(m));
        if let Some(modele) = modele {
            modeles.poses.push(crate::vehicules::PoseVehicule {
                numero: a.numero,
                voiture: 0,
                modele,
                centre: c,
                cap,
                echelle: k,
                vol: Some(crate::vehicules::Vol {
                    phase: a.phase,
                    mouvement: extrapolation.mouvement(a.numero).unwrap_or_default(),
                    hauteur: h,
                }),
                tourelle: None,
                site: None,
                orientation: None,
            });
        } else if fixe {
            // Avion : aile delta et plans canard (silhouette du Rafale, 15 m × 11 m), dérive.
            let trait_ = if a.phase == PhaseVol::Panne { panne } else { couleur };
            let q = |x: f32, y: f32| c + (avant * x + cote * y) * k;
            gizmos.linestrip(
                AVION.iter().map(|&(x, y)| q(x, y)).chain(AVION.iter().rev().map(|&(x, y)| q(x, -y))),
                trait_,
            );
            for s in [1.0, -1.0] {
                gizmos.line(q(2.8, 0.8 * s), q(1.6, 2.6 * s), trait_);
            }
            gizmos.line(q(-5.0, 0.0), q(-7.2, 0.0) + Vec3::Z * 2.6 * k, trait_);
        } else {
            let trait_ = if a.phase == PhaseVol::Panne { panne } else { couleur };
            // Fuselage : de 7 m devant à 6 m derrière le mât, 3,2 m de large ; poutre jusqu'à 15 m.
            let f =
                [c + avant * 7.0 * k, c + cote * 1.6 * k, c - avant * 6.0 * k, c - cote * 1.6 * k, c + avant * 7.0 * k];
            gizmos.linestrip(f, trait_);
            let queue = c - avant * 15.0 * k;
            gizmos.line(c - avant * 6.0 * k, queue, trait_);
            gizmos.line(queue - Vec3::Z * 1.2 * k, queue + Vec3::Z * 1.8 * k, trait_);
            // Rotor : disque et quatre pales, qui tournent sauf posé.
            let rotor = c + Vec3::Z * 0.5 * k;
            gizmos.circle(Isometry3d::from_translation(rotor), r, Color::srgba(0.93, 0.89, 0.82, 0.25)).resolution(24);
            let angle = if a.phase == PhaseVol::Pose { cap + FRAC_PI_2 / 2.0 } else { temps * VITESSE_ROTOR };
            for q in 0..2 {
                let t = angle + q as f32 * FRAC_PI_2;
                let d = Vec3::new(t.cos(), t.sin(), 0.0) * r;
                gizmos.line(rotor - d, rotor + d, pales);
            }
        }
        // Son ombre, sauf posé sur le pont d'un navire : elle serait sur la mer, sous la coque.
        if h > 0.5 && !(a.pont.is_some() && a.phase == PhaseVol::Pose) {
            gizmos.circle(Isometry3d::from_translation(bas), r, ombre).resolution(16);
            gizmos.line(bas, c, ombre);
        }
        if sel.selection.0.contains(&a.numero) {
            gizmos.circle(Isometry3d::from_translation(c), r * 1.4, jaune).resolution(24);
            // En route vers le pont d'un navire : un trait jusqu'à lui.
            let navire = a.pont.filter(|_| a.phase != PhaseVol::Pose);
            if let Some(n) = navire.and_then(|n| state.navires.iter().find(|x| x.numero == n)) {
                let q = sol(v, relief, extrapolation.position(n.numero).unwrap_or(n.pos));
                gizmos.line(c, q, Color::srgba(0.93, 0.89, 0.82, 0.3));
            }
            if let Some(b) = a.but {
                let b = sol(v, relief, b);
                gizmos.line(c, b, Color::srgba(0.93, 0.89, 0.82, 0.3));
                gizmos.circle(Isometry3d::from_translation(b), r, jaune).resolution(16);
                gizmos.line(b - cote * r * 0.5, b + cote * r * 0.5, jaune);
            }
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
    use std::f32::consts::TAU;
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
        let cap = extrapolation.cap(m.numero).unwrap_or(f32::from(m.cap) / 256.0 * TAU);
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
        let eau = bombe.and_then(|b| b.eau).map(|e| e.extinction);
        match (eau, modele) {
            (Some(e), _) => jets::rideau(gizmos, c, (avant, cote), e.rayon, e.retardant, v.echelle),
            (None, Some(modele)) => modeles.poses.push(crate::vehicules::PoseVehicule {
                numero: m.numero,
                voiture: 0,
                modele,
                centre: c,
                cap,
                echelle: k,
                vol: None,
                tourelle: None,
                site: None,
                orientation: Some(Quat::from_mat3(&Mat3::from_cols(avant, cote, dessus))),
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
        if h > 0.5 {
            gizmos.circle(Isometry3d::from_translation(bas), r, ombre).resolution(12);
            gizmos.line(bas, c, ombre);
        }
        if choisie {
            gizmos.circle(Isometry3d::from_translation(c), 2.5 * r, jaune).resolution(16);
            gizmos.line(c, impact, Color::srgba(0.93, 0.89, 0.82, 0.3));
            // Ce qu'elle mouille ou éclaire, ou sa distance de sécurité : éclats, souffle qui blesse (G-05).
            let leger = state.catalogue.as_ref().and_then(|c| c.sante()).map_or(1.5, |r| r.souffle_leger);
            let eclaire = bombe.and_then(|b| b.fusee).map(|f| f.rayon);
            let effet = eau.map(|e| e.rayon).or(eclaire).or(bombe.map(|b| b.charge.securite(leger)));
            gizmos.circle(Isometry3d::from_translation(impact), effet.unwrap_or(20.0), couleur).resolution(32);
        }
    }
}

/// Plateformes de largage sous voile : la plateforme (6 × 2,7 m), ses suspentes et trois
/// voiles rondes au-dessus ; au sol, la voile affalée à côté (le temps de l'état suivant).
/// Avec `modeles`, tout cela est en modèles (`constructions::afficher_plateformes`) : seule
/// l'ombre reste en traits.
pub(super) fn dessiner_plateformes(
    v: &Vue,
    relief: Option<&Terrain>,
    state: &ClientState,
    ex: &Extrapolees,
    modeles: bool,
    gizmos: &mut Gizmos,
) {
    let caisse = crate::charte::CUIVRE;
    let voile = Color::srgb(0.55, 0.6, 0.45);
    let ombre = Color::srgba(0.0, 0.0, 0.0, 0.4);
    // De loin, une taille minimale à l'écran.
    let k = if modeles { 1.0 } else { (PIXELS_AERONEF * v.echelle / crate::selection::RAYON_AERONEF).max(1.0) };
    for p in &state.plateformes {
        let bas = sol(v, relief, p.pos);
        let h = if relief.is_some() { f32::from(p.hauteur) / 10.0 + ex.ecart(p.numero) } else { 0.0 };
        let c = bas + Vec3::Z * h;
        let cap = Quat::from_rotation_z(f32::from(p.cap) / 256.0 * std::f32::consts::TAU);
        let coins = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(x, y)| c + cap * Vec3::new(3.05 * k * x, 1.35 * k * y, 0.0));
        if !modeles {
            for i in 0..4 {
                gizmos.line(coins[i], coins[(i + 1) % 4], caisse);
                gizmos.line(coins[i], coins[i] + Vec3::Z * 1.2 * k, caisse);
            }
        }
        if h > 1.0 {
            // Trois voiles de 15 m, à 25 m au-dessus, reliées aux coins.
            if !modeles {
                for place in crate::constructions::voiles_en_vol() {
                    let centre = c + place.translation * k;
                    gizmos.circle(Isometry3d::from_translation(centre), 7.5 * k, voile).resolution(16);
                    for coin in &coins {
                        gizmos.line(*coin, centre, voile.with_alpha(0.4));
                    }
                }
            }
            gizmos.circle(Isometry3d::from_translation(bas), 4.0 * k, ombre).resolution(12);
        } else if !modeles {
            // Au sol : la voile affalée, une tache allongée sous le vent.
            gizmos.ellipse(
                Isometry3d::from_translation(bas + Vec3::new(10.0 * k, 0.0, 0.0)),
                Vec2::new(8.0 * k, 3.0 * k),
                voile,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn munition_dans_l_axe_de_sa_trajectoire() {
        let m = |vitesse, vz| crate::extrapolation::Mouvement { vitesse, vz, virage: 0.0 };
        // Vers le nord : un obus part nez haut à 45°, puis retombe nez bas.
        let nord = std::f32::consts::FRAC_PI_2;
        let monte = axe_munition(nord, m(200.0, 200.0)).unwrap();
        assert!(monte.distance(Vec3::new(0.0, 0.5f32.sqrt(), 0.5f32.sqrt())) < 1e-4, "{monte:?}");
        assert!(axe_munition(nord, m(200.0, -200.0)).unwrap().z < -0.7);
        // Un seul état reçu : pas d'axe, elle vise le point d'impact.
        assert_eq!(axe_munition(nord, m(0.0, 0.0)), None);
    }
}
