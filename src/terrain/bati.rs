//! Bâtiments des tiles (B-02) : morceaux posés selon la distance, dégâts du souffle montrés au
//! passage du front (G-05), effondrements. Les maillages sont dans [`crate::batiments`].

use beta1_common::affichage::Affichage;
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{BATIMENT_BRULE, BATIMENT_EFFONDRE};
use bevy::prelude::*;

use super::maillage::{Cadre, Travail, Travaux, mesh};
use super::{Terrain, Tuile};
use crate::app::{CameraPrincipale, StateRes, VueRes};
use crate::batiments;
use crate::nucleaire::{Detonation, Nucleaire};
use crate::rendu::{Facade, MatBatiment};
use crate::vue::Vue;

/// Niveau de relief le moins fin qui porte tous les bâtiments (jusqu'à 7 km) ; le bâti
/// lointain va jusqu'au niveau des réglages (`crate::options::niveau_batiments`, 3 par défaut).
const NIVEAU_BATI: u8 = 2;
/// Durée d'un effondrement (s, horloge de l'explosion).
const DUREE_CHUTE: f64 = 1.6;

/// Rend les maillages des bâtiments d'une tile.
pub(super) fn rendre(commands: &mut Commands, meshes: &mut Assets<Mesh>, entites: &mut Vec<(Entity, Handle<Mesh>)>) {
    for (e, h) in entites.drain(..) {
        commands.entity(e).despawn();
        meshes.remove(&h);
    }
}

/// Bâtiments : tiles qui en portent à moins de 12 km (niveau de relief voulu),
/// rendus plus loin, posés comme le relief, cachés sur la carte et le globe ; les
/// tiles dont des morceaux manquent vont dans `travaux`. Sans affichage du
/// serveur, ni grain (reçu ou absent), rien n'est maillé.
pub(super) fn batir(
    commands: &mut Commands,
    cadre: Cadre,
    t: &mut Terrain,
    affichage: Option<&Affichage>,
    meshes: &mut Assets<Mesh>,
    poses: &mut Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    travaux: &mut Travaux,
) {
    let Cadre { v, visible, camera } = cadre;
    let pret = affichage.is_some() && t.grain.is_some();
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { sol, niveau, bati, bati_faits, bati_entites, bati_loin, degats, .. } = tuile else {
            continue;
        };
        let jusqu_a = crate::options::niveau_batiments();
        let voulu = visible && bati.is_some() && niveau.is_some_and(|n| n <= jusqu_a);
        let loin = niveau.is_some_and(|n| n > NIVEAU_BATI.min(jusqu_a));
        // Passée d'un côté à l'autre des 7 km : refaite au niveau voulu.
        if voulu && *bati_faits > 0 && *bati_loin != loin {
            rendre(commands, meshes, bati_entites);
            degats.vider();
            *bati_faits = 0;
        }
        if voulu && *bati_faits == 0 {
            *bati_loin = loin;
        }
        if !voulu {
            if *bati_faits > 0 && !visible {
                // Globe ou carte : caché, gardé pour le retour au sol.
                for (e, _) in bati_entites.iter() {
                    if let Ok((_, mut vis)) = poses.get_mut(*e) {
                        *vis = Visibility::Hidden;
                    }
                }
            } else if *bati_faits > 0 {
                rendre(commands, meshes, bati_entites);
                degats.vider();
                *bati_faits = 0;
            }
            continue;
        }
        let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
        for (e, _) in bati_entites.iter() {
            if let Ok((mut tr, mut vis)) = poses.get_mut(*e) {
                tr.translation = Vec3::new(c[0], c[1], 0.0);
                if *vis != Visibility::Inherited {
                    *vis = Visibility::Inherited;
                }
            }
        }
        if pret && (*bati_faits < batiments::MORCEAUX || degats.a_faire()) {
            let d = camera.distance(Vec3::new(c[0], c[1], sol.altitude([0.0, 0.0])));
            travaux.push((1, d, Travail::Bati(*id)));
        }
    }
}

/// Maille les morceaux de bâtiments qui manquent à la tile `id`, aux teintes du
/// style de son département, tant que `budget` n'est pas atteint ; rend le
/// nombre de sommets maillés.
#[allow(clippy::too_many_arguments)]
pub(super) fn faire_bati(
    commands: &mut Commands,
    v: &Vue,
    t: &mut Terrain,
    id: TileId,
    affichage: Option<&Affichage>,
    meshes: &mut Assets<Mesh>,
    mats_bati: &mut Assets<MatBatiment>,
    budget: usize,
) -> usize {
    let Terrain { tiles, paquets, materiaux_bati, grain, .. } = t;
    let (Some(affichage), Some(grain)) = (affichage, grain.clone()) else { return 0 };
    let Some(Tuile::Prete { sol, bati: Some(bati), departement, bati_faits, bati_entites, bati_loin, degats, .. }) =
        tiles.get_mut(&id)
    else {
        return 0;
    };
    let d = paquets.as_ref().and_then(|p| p.departements().get(*departement)).map_or("", |(d, _)| d.as_str());
    let style = affichage.style(d);
    let materiau = materiaux_bati
        .entry(style.id.clone())
        .or_insert_with(|| {
            mats_bati.add(MatBatiment {
                base: StandardMaterial {
                    base_color: Color::WHITE,
                    perceptual_roughness: 1.0,
                    reflectance: 0.1,
                    ..default()
                },
                extension: Facade::new(&style.facade, grain),
            })
        })
        .clone();
    let c = v.monde(Pos { tile: id, local: [0.0, 0.0] });
    let mut sommets = 0;
    // Bâtiments qui s'effondrent (P-27) : leur maillage d'avant, qui s'affaisse.
    for (liste, dir, debut) in std::mem::take(&mut degats.chutes) {
        let m = bati.mailler_ces(liste.iter().copied(), sol, style, *bati_loin);
        if m.indices.is_empty() {
            continue;
        }
        sommets += m.positions.len();
        let centres = bati.centres();
        let n = liste.len().max(1) as f32;
        let pivot = liste.iter().map(|(i, _)| sol.altitude(centres[*i as usize])).sum::<f32>() / n;
        let h = meshes.add(mesh(m));
        commands.spawn((
            Mesh3d(h.clone()),
            MeshMaterial3d(materiau.clone()),
            Transform::from_xyz(c[0], c[1], 0.0),
            bevy::light::NotShadowCaster,
            Chute { tile: id, debut, pivot, dir, mesh: h },
        ));
    }
    // Morceaux à refaire : le nouveau maillage posé avant que l'ancien ne parte (pas de trou).
    let refaire: Vec<usize> = std::mem::take(&mut degats.refaire);
    for k in refaire {
        let m = bati.mailler(k, sol, style, *bati_loin, &degats.etats);
        sommets += m.positions.len();
        let neuf = (!m.indices.is_empty()).then(|| {
            let h = meshes.add(mesh(m));
            let mut e = commands.spawn((
                Mesh3d(h.clone()),
                MeshMaterial3d(materiau.clone()),
                Transform::from_xyz(c[0], c[1], 0.0),
            ));
            if *bati_loin {
                e.insert(bevy::light::NotShadowCaster);
            }
            (e.id(), h)
        });
        let mut i = 0;
        while i < bati_entites.len() {
            if degats.morceaux.get(i) == Some(&k) {
                let (e, h) = bati_entites.remove(i);
                degats.morceaux.remove(i);
                commands.entity(e).despawn();
                meshes.remove(&h);
            } else {
                i += 1;
            }
        }
        if let Some(x) = neuf {
            bati_entites.push(x);
            degats.morceaux.push(k);
        }
    }
    while *bati_faits < batiments::MORCEAUX && sommets < budget {
        let k = *bati_faits;
        *bati_faits += 1;
        if bati.morceaux[k].is_empty() {
            continue;
        }
        let m = bati.mailler(k, sol, style, *bati_loin, &degats.etats);
        if m.indices.is_empty() {
            continue;
        }
        sommets += m.positions.len();
        let h = meshes.add(mesh(m));
        let mut e =
            commands.spawn((Mesh3d(h.clone()), MeshMaterial3d(materiau.clone()), Transform::from_xyz(c[0], c[1], 0.0)));
        if *bati_loin {
            e.insert(bevy::light::NotShadowCaster);
        }
        bati_entites.push((e.id(), h));
        degats.morceaux.push(k);
    }
    sommets
}

/// Un effondrement à montrer : bâtiments et leur état d'avant, sens du souffle, horloge de l'explosion.
type ChuteAFaire = (Vec<(u32, u8)>, [f32; 2], f64);

/// Dégâts du souffle sur les bâtiments d'une tile (P-27).
#[derive(Default)]
pub(super) struct DegatsBati {
    /// Morceau de chaque entité de `bati_entites`, dans le même ordre.
    morceaux: Vec<usize>,
    /// État montré de chaque bâtiment (vide : tous intacts).
    etats: Vec<u8>,
    /// Morceaux à refaire, chacun une fois.
    refaire: Vec<usize>,
    /// Effondrements à montrer.
    chutes: Vec<ChuteAFaire>,
    /// Heure d'arrivée du front sur chaque bâtiment (horloge de l'explosion), avec sa clé.
    arrivees: Option<((usize, usize, u64), Vec<f64>)>,
}

impl DegatsBati {
    /// Tout le bâti de la tile est rendu : plus rien d'ancien à remplacer ni à faire tomber.
    fn vider(&mut self) {
        self.morceaux.clear();
        self.refaire.clear();
        self.chutes.clear();
    }

    fn a_faire(&self) -> bool {
        !self.refaire.is_empty() || !self.chutes.is_empty()
    }

    /// Prend l'état à montrer de chaque bâtiment : ceux qui changent, dans un des `faits`
    /// premiers morceaux (déjà maillés), font refaire le leur (`morceau`). Rend les bâtiments
    /// qui s'effondrent, avec leur état d'avant.
    fn montrer(
        &mut self,
        voulus: impl ExactSizeIterator<Item = u8>,
        morceau: impl Fn(usize) -> usize,
        faits: usize,
    ) -> Vec<(u32, u8)> {
        if self.etats.len() != voulus.len() {
            self.etats = vec![0; voulus.len()];
        }
        let mut chute = Vec::new();
        for (i, voulu) in voulus.enumerate() {
            let avant = std::mem::replace(&mut self.etats[i], voulu);
            if voulu == avant {
                continue;
            }
            let k = morceau(i);
            if k >= faits {
                continue;
            }
            if !self.refaire.contains(&k) {
                self.refaire.push(k);
            }
            if degre(voulu) == BATIMENT_EFFONDRE && degre(avant) != BATIMENT_EFFONDRE {
                chute.push((i as u32, avant));
            }
        }
        chute
    }
}

/// Degré des dégâts d'un état montré, sans le bit de la carcasse brûlée.
fn degre(etat: u8) -> u8 {
    etat & 3
}

/// État à montrer d'un bâtiment : ses dégâts une fois le front passé, et le bit de la
/// carcasse brûlée.
fn montre(etat: u8, passe: bool, brule: bool) -> u8 {
    (if passe { etat } else { 0 }) | if brule { batiments::BRULE } else { 0 }
}

/// Heure d'arrivée du front sur chaque bâtiment de la tile `id` (états et centres, dans le même
/// ordre), au plus tôt des explosions ; un bâtiment intact n'attend rien. Sans explosion connue :
/// tout de suite.
fn arrivees(id: TileId, etats: &[u8], centres: &[[f32; 2]], detonations: &[Detonation]) -> Vec<f64> {
    let sans = if detonations.is_empty() { f64::NEG_INFINITY } else { f64::INFINITY };
    let front = |local: [f32; 2]| {
        let p = Pos { tile: id, local };
        let arrivee = |d: &Detonation| {
            let v = d.pied.vector_to(p);
            d.debut + f64::from(d.lois.arrivee(v[0].hypot(v[1])))
        };
        detonations.iter().map(arrivee).fold(sans, f64::min)
    };
    etats.iter().zip(centres).map(|(&e, &c)| if e == 0 { f64::INFINITY } else { front(c) }).collect()
}

/// Sens du souffle sur la tile `id` : du point zéro de la première explosion vers elle.
fn sens_du_souffle(id: TileId, detonations: &[Detonation]) -> [f32; 2] {
    detonations.first().map_or([0.0, 0.0], |d| {
        let v = d.pied.vector_to(Pos { tile: id, local: [0.0, 0.0] });
        let l = v[0].hypot(v[1]).max(1.0);
        [v[0] / l, v[1] / l]
    })
}

/// P-27 : l'état des bâtiments envoyé par le serveur, montré au passage du front de choc ;
/// les morceaux touchés sont refaits, les effondrements lancés.
pub(super) fn degats_bati(state: Res<StateRes>, nucleaire: Res<Nucleaire>, mut terrain: ResMut<Terrain>) {
    if state.0.degats.is_empty() {
        return;
    }
    let h = nucleaire.horloge;
    for (id, tuile) in &mut terrain.tiles {
        let Tuile::Prete { bati: Some(bati), bati_faits, degats, .. } = tuile else { continue };
        let Some(etats) = state.0.degats.get(id) else { continue };
        if etats.len() != bati.bats.len() {
            continue;
        }
        let cle = (std::sync::Arc::as_ptr(etats) as usize, nucleaire.detonations.len(), nucleaire.calage);
        if degats.arrivees.as_ref().is_none_or(|(c, _)| *c != cle) {
            let arr = arrivees(*id, etats, &bati.centres(), &nucleaire.detonations);
            let n = etats.iter().filter(|&&e| e > 0).count();
            let premier = arr.iter().copied().fold(f64::INFINITY, f64::min) - h;
            info!("P-27 : dégâts de la tile ({}, {}) : {n} bâtiments touchés, front dans {premier:.1} s", id.ix, id.iy);
            degats.arrivees = Some((cle, arr));
        }
        let Some((cle, arr)) = degats.arrivees.take() else { continue };
        let feux = state.0.feux_bati.get(id);
        let brule = |i: usize| feux.is_some_and(|f| f.get(i) == Some(&BATIMENT_BRULE));
        let voulus = etats.iter().zip(&arr).enumerate().map(|(i, (&e, &a))| montre(e, h >= a, brule(i)));
        let chute = degats.montrer(voulus, |i| batiments::morceau(&bati.bats[i]), *bati_faits);
        degats.arrivees = Some((cle, arr));
        if !chute.is_empty() {
            degats.chutes.push((chute, sens_du_souffle(*id, &nucleaire.detonations), h));
        }
    }
}

/// Un bâtiment qui s'effondre : son maillage d'avant s'affaisse sur ses gravats.
#[derive(Component)]
pub(super) struct Chute {
    tile: TileId,
    debut: f64,
    pivot: f32,
    dir: [f32; 2],
    mesh: Handle<Mesh>,
}

/// Les effondrements en cours : le maillage d'avant s'affaisse en accélérant (le pied tient,
/// le haut tombe), poussé un peu par le souffle, puis disparaît sous les gravats.
pub(super) fn animer_chutes(
    mut commands: Commands,
    vue: Res<VueRes>,
    nucleaire: Res<Nucleaire>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut chutes: Query<(Entity, &mut Transform, &Chute)>,
) {
    let Some(v) = &vue.0 else { return };
    for (e, mut tr, c) in &mut chutes {
        let t = ((nucleaire.horloge - c.debut) / DUREE_CHUTE) as f32;
        if t >= 1.0 {
            commands.entity(e).despawn();
            meshes.remove(&c.mesh);
            continue;
        }
        let t = t.max(0.0);
        let s = 1.0 - 0.94 * t * t;
        let o = v.monde(Pos { tile: c.tile, local: [0.0, 0.0] });
        let pousse = 4.0 * t * t;
        tr.translation = Vec3::new(o[0] + c.dir[0] * pousse, o[1] + c.dir[1] * pousse, c.pivot * (1.0 - s));
        tr.scale = Vec3::new(1.0, 1.0, s);
    }
}

#[cfg(test)]
mod tests {
    use beta1_common::nucleaire::Explosion;
    use beta1_common::protocol::BATIMENT_EVENTRE;

    use super::super::essais::{centre, tile_en};
    use super::*;

    #[test]
    fn front_au_plus_tot_des_explosions() {
        let id = tile_en(146);
        let (etats, centres) = ([0, 1, 1], [[0.0, 0.0], [0.0, 0.0], [400.0, 0.0]]);
        assert_eq!(arrivees(id, &etats, &centres, &[])[1], f64::NEG_INFINITY, "sans explosion connue : tout de suite");
        let e = |ix, debut| Detonation::new(Explosion::new(300.0, 1500.0), centre(tile_en(ix)), debut);
        let a = arrivees(id, &etats, &centres, &[e(143, 10.0)]);
        assert_eq!(a[0], f64::INFINITY, "intact : rien à attendre");
        assert!(10.0 < a[1] && a[1] < a[2], "le plus proche du point zéro d'abord : {a:?}");
        let deux = arrivees(id, &etats, &centres, &[e(143, 10.0), e(146, 0.0)]);
        assert!(deux[1] < a[1]);
        assert_eq!(sens_du_souffle(id, &[e(143, 0.0)]), [1.0, 0.0]);
        assert_eq!(sens_du_souffle(id, &[]), [0.0, 0.0]);
    }

    #[test]
    fn degats_montres_au_passage_du_front() {
        assert_eq!(montre(BATIMENT_EFFONDRE, false, false), 0);
        assert_eq!(montre(BATIMENT_EFFONDRE, true, false), BATIMENT_EFFONDRE);
        assert_eq!(montre(BATIMENT_EVENTRE, true, true), BATIMENT_EVENTRE | batiments::BRULE);

        // Bâtiments 0 et 1 dans le morceau 0, 2 dans le morceau 1, 3 dans le 5, pas encore maillé.
        let morceau = |i: usize| [0, 0, 1, 5][i];
        let mut d = DegatsBati::default();
        assert!(d.montrer([0; 4].into_iter(), morceau, 2).is_empty() && !d.a_faire());
        let voulus = [BATIMENT_EVENTRE, BATIMENT_EFFONDRE, 0, BATIMENT_EFFONDRE];
        assert_eq!(d.montrer(voulus.into_iter(), morceau, 2), [(1, 0)], "un effondrement à montrer");
        assert_eq!(d.refaire, [0], "chaque morceau une fois ; le 5 se maillera déjà effondré");
        // Rien de neuf : rien à refaire. La carcasse qui brûle ne s'effondre pas une seconde fois.
        d.refaire.clear();
        assert!(d.montrer(voulus.into_iter(), morceau, 2).is_empty() && !d.a_faire());
        let brulee = [voulus[0], voulus[1] | batiments::BRULE, 0, voulus[3]];
        assert!(d.montrer(brulee.into_iter(), morceau, 2).is_empty());
        assert_eq!(d.refaire, [0]);
    }
}
