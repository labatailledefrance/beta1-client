//! Orages (A-11) : sous une pluie d'orage, la foudre tombe autour du point visé, l'éclair illumine le ciel et le sol, le
//! tonnerre suit à la vitesse du son. Affichage seul : la foudre ne touche ni n'allume rien.
//!
//! Où et quand elle tombe se tire de l'heure de la partie et du lieu : tous les joueurs voient les mêmes éclairs, sans que
//! le serveur en envoie un seul. Les orages du reste du ciel ont les leurs, qu'on voit de loin illuminer leurs nuages.
//!
//! **Mode épilepsie** (C-08) : ni le ciel ni le sol ne s'éclairent ; le trait de l'éclair monte et s'éteint lentement. Sans
//! lui, deux coups par éclair, un seul au loin, et un éclair toutes les [`ECART`] secondes au plus : trois éclats par seconde
//! au plus (WCAG 2.3.1). La foudre proche n'attend jamais celle du loin, qui se tait pour elle.

use bevy::audio::{AddAudioSource, Volume};
use bevy::prelude::*;

use beta1_common::geo::{Pos, TileId};

use crate::accessibilite::{self, Accessibilite};
use crate::app::{CameraPrincipale, GlobeRes, VueRes};
use crate::grondement::Tonnerre;
use crate::nombres::hacher;
use crate::options::{Canal, Volumes};
use crate::state::StateRes;
use crate::terrain::Terrain;

/// Côté des mailles où la foudre se tire (tiles), et mailles tirées de part et d'autre de celle du point visé.
const MAILLE: i32 = 8;
const MAILLES: i32 = 2;
/// Au-delà, les éclairs sont ceux des autres orages du ciel (m) : le tirage des mailles s'arrête avant.
const AU_LOIN: f32 = 30_000.0;
/// Durée d'un tirage (s) : au plus un éclair par maille.
const CRENEAU: f64 = 10.0;
/// Chance qu'une maille ait un éclair pendant un tirage : sous un orage faible, et ce qu'y ajoute le plus violent. Sur les
/// 25 mailles, un éclair toutes les 40 s à toutes les 8 s.
const CHANCE: (f32, f32) = (0.01, 0.04);
/// Temps entre deux éclairs au moins (s).
const ECART: f64 = 1.5;
/// Second coup d'un éclair : combien de temps après le premier (s).
const SECOND_COUP: f32 = 0.22;
/// Le trait se voit pendant (s) ; en mode épilepsie, il s'éteint entre ces deux âges.
const TRAIT: f32 = 0.45;
const TRAIT_DOUX: (f32, f32) = (1.5, 3.0);
/// Distance à laquelle un éclair n'illumine plus que moitié moins (m).
const PORTEE_LUMIERE: f32 = 5000.0;
/// Un éclair se voit à travers la pluie d'aussi loin que tant de fois la visibilité ; au-delà, on n'en voit que la lueur.
const PERCE: f32 = 2.0;
/// Base des nuages quand la météo ne donne pas de plafond, et bornes de ce qu'elle donne (m).
const BASE: f32 = 1200.0;
const BASES: (f32, f32) = (300.0, 2000.0);
/// Au-delà, on n'entend plus le tonnerre (m).
const AUDIBLE: f32 = 18_000.0;

/// Un éclair : quand il tombe (s, heure de la partie), où, et la graine de sa forme.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Chute {
    instant: f64,
    ou: Pos,
    graine: u64,
}

/// Un tonnerre en route : quand on l'entendra (s, heure de la partie), d'où il vient (m), sa graine.
#[derive(Debug, Clone, Copy, PartialEq)]
struct EnRoute {
    arrivee: f64,
    distance: f32,
    graine: u64,
}

/// La foudre autour du point visé.
#[derive(Resource, Default)]
pub(crate) struct Foudre {
    /// Heure de la partie (s), avancée image par image et recalée sur celle du serveur.
    horloge: Option<f64>,
    dernier: Option<Chute>,
    /// Le dernier éclair des autres orages du ciel, tant qu'il n'en est pas tombé un plus près.
    au_loin: Option<Chute>,
    tonnerres: Vec<EnRoute>,
    /// Ce que l'éclair en cours ajoute à la lumière (0 à 1), lu par [`crate::ciel_rendu`].
    pub(crate) eclat: f32,
    /// Ce que l'éclair en cours donne à son nuage (0 à 1).
    dans_le_nuage: f32,
}

impl Foudre {
    /// Pose l'éclair en cours dans les réglages `u` du moteur volumétrique, pour la vue `v`.
    pub(crate) fn poser(&self, u: &mut crate::volumes::Volumes, v: &crate::vue::Vue) {
        let Some(c) = self.au_loin.or(self.dernier) else { return };
        let [x, y] = v.monde(c.ou);
        u.foudre = Vec4::new(x, y, self.dans_le_nuage, u.foudre.w);
    }
}

/// Le trait d'un éclair, plus épais que les autres.
#[derive(Default, Reflect, GizmoConfigGroup)]
struct TraitFoudre;

pub(crate) struct OragesPlugin;

impl Plugin for OragesPlugin {
    fn build(&self, app: &mut App) {
        app.add_audio_source::<Tonnerre>();
        app.init_gizmo_group::<TraitFoudre>().init_resource::<Foudre>().add_systems(Startup, epaissir).add_systems(
            Update,
            (suivre, dessiner).chain().in_set(crate::etapes::EtapeImage::Scene).after(crate::nuages::suivre),
        );
    }
}

fn epaissir(mut traits: ResMut<GizmoConfigStore>) {
    traits.config_mut::<TraitFoudre>().0.line.width = 5.0;
}

/// Force de l'orage : celle du temps qu'il fait ou, pour les essais, `LBDF_ORAGE` (0 à 1).
fn force(m: &beta1_common::protocol::MeteoLocale) -> Option<f32> {
    let imposee = std::env::var("LBDF_ORAGE").ok().and_then(|x| x.parse::<f32>().ok());
    imposee.map(|x| x.clamp(0.0, 1.0)).or_else(|| crate::ciel::orage(m))
}

/// Réel dans [0, 1[ tiré de `x`.
fn part(x: u64) -> f32 {
    (hacher(x) >> 40) as f32 / (1u64 << 24) as f32
}

/// Éclairs tombés après `avant` et jusqu'à `apres` (s) autour de `centre`, sous un orage de force `force`, du premier au
/// dernier.
fn chutes(avant: f64, apres: f64, centre: Pos, force: f32) -> Vec<Chute> {
    let creneau = |t: f64| (t / CRENEAU).floor() as i64;
    let maille = [centre.tile.ix.div_euclid(MAILLE), centre.tile.iy.div_euclid(MAILLE)];
    let mut v = Vec::new();
    for k in creneau(avant)..=creneau(apres) {
        for dx in -MAILLES..=MAILLES {
            for dy in -MAILLES..=MAILLES {
                let [x, y] = [maille[0] + dx, maille[1] + dy];
                let graine = hacher(hacher(k as u64) ^ (u64::from(x as u32) << 32 | u64::from(y as u32)));
                let tirage = |n: u64| part(graine.wrapping_add(n));
                let instant = (k as f64 + f64::from(tirage(1))) * CRENEAU;
                if tirage(0) >= CHANCE.0 + CHANCE.1 * force || instant <= avant || instant > apres {
                    continue;
                }
                let dans = |n: u64| (tirage(n) * MAILLE as f32) as i32;
                let tile = TileId { ix: x * MAILLE + dans(2), iy: y * MAILLE + dans(3) };
                let local = [4, 5].map(|n| (tirage(n) - 0.5) * 1000.0);
                if tile.zone() == centre.tile.zone() {
                    v.push(Chute { instant, ou: Pos { tile, local }, graine });
                }
            }
        }
    }
    v.sort_by(|a, b| a.instant.total_cmp(&b.instant));
    v
}

/// Éclairs tombés après `avant` et jusqu'à `apres` (s) dans les orages `orages` (lieu, force), à plus de [`AU_LOIN`] de
/// `centre`, dans l'ordre.
fn chutes_au_loin(avant: f64, apres: f64, centre: Pos, orages: impl Iterator<Item = (Pos, f32)>) -> Vec<Chute> {
    let creneau = |t: f64| (t / CRENEAU).floor() as i64;
    let mut v = Vec::new();
    for (lieu, force) in orages.filter(|(p, _)| p.distance(centre) > AU_LOIN) {
        for k in creneau(avant)..=creneau(apres) {
            let ou = u64::from(lieu.tile.ix as u32) << 32 | u64::from(lieu.tile.iy as u32);
            let graine = hacher(hacher(k as u64) ^ ou);
            let tirage = |n: u64| part(graine.wrapping_add(n));
            let instant = (k as f64 + f64::from(tirage(1))) * CRENEAU;
            if tirage(0) < CHANCE.0 + CHANCE.1 * force && instant > avant && instant <= apres {
                let ecart = [2, 3].map(|n| (tirage(n) - 0.5) * 8000.0);
                v.push(Chute { instant, ou: lieu.offset(ecart), graine });
            }
        }
    }
    v.sort_by(|a, b| a.instant.total_cmp(&b.instant));
    v
}

/// Ce qu'un éclair d'âge `age` (s) donne de lumière, de 0 à 1 : deux coups, le second plus faible et plus long.
fn eclat(age: f32) -> f32 {
    let coup = |t: f32, duree: f32| if t < 0.0 { 0.0 } else { (-t / duree).exp() };
    coup(age, 0.07).max(0.7 * coup(age - SECOND_COUP, 0.12))
}

/// Opacité du trait d'un éclair d'âge `age` (s) ; en mode épilepsie, une lueur qui monte et s'éteint lentement.
fn trait_visible(age: f32, epilepsie: bool) -> f32 {
    if age < 0.0 {
        0.0
    } else if epilepsie {
        let fin = 1.0 - ((age - TRAIT_DOUX.0) / (TRAIT_DOUX.1 - TRAIT_DOUX.0)).clamp(0.0, 1.0);
        accessibilite::eclat(age, true) * fin
    } else if age < TRAIT {
        eclat(age).max(0.25)
    } else {
        0.0
    }
}

/// Fait tomber la foudre, éclaire le ciel, et fait entendre le tonnerre quand il arrive.
pub(crate) fn suivre(
    mut commands: Commands,
    mut f: ResMut<Foudre>,
    (state, vue, globe, terrain): (Res<StateRes>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    (temps, nuages, acces): (Res<Time>, Res<crate::nuages::Nuages>, Res<Accessibilite>),
    cameras: Query<&Transform, With<CameraPrincipale>>,
    mut sons: ResMut<Assets<Tonnerre>>,
    volumes: Option<Res<Volumes>>,
) {
    let f = &mut *f;
    let (Some(v), Some(heure), Ok(oeil), false) = (&vue.0, state.0.heure(0.0), cameras.single(), globe.actif()) else {
        *f = Foudre::default();
        return;
    };
    let recue = heure as f64 / 1000.0;
    let avant = f.horloge.unwrap_or(recue);
    let maintenant = avant + temps.delta_secs_f64();
    // Loin de l'heure du serveur (partie rejointe, serveur qui ralentit), on s'y recale sans rattraper les éclairs.
    let maintenant = if (recue - maintenant).abs() > 1.0 { recue } else { maintenant };
    f.horloge = Some(maintenant);
    // Un monde reparti de plus tôt oublie l'éclair d'avant.
    f.dernier = f.dernier.filter(|c| c.instant < maintenant + 60.0);
    f.au_loin = f.au_loin.filter(|c| c.instant < maintenant + 60.0);
    if (avant..avant + 1.0).contains(&maintenant) {
        let ici = force(&state.0.meteo).map(|force| chutes(avant, maintenant, v.centre, force)).unwrap_or_default();
        for c in ici {
            if f.dernier.is_some_and(|d| c.instant - d.instant < ECART) {
                continue;
            }
            (f.dernier, f.au_loin) = (Some(c), None);
            let distance = oeil.translation.distance(crate::app::sol(v, Some(&terrain), c.ou));
            if distance < AUDIBLE {
                let arrivee = c.instant + f64::from(distance / crate::grondement::SON);
                f.tonnerres.push(EnRoute { arrivee, distance, graine: c.graine });
            }
        }
        for c in chutes_au_loin(avant, maintenant, v.centre, nuages.orages(v.centre)) {
            if [f.dernier, f.au_loin].iter().flatten().all(|d| c.instant - d.instant >= ECART) {
                f.au_loin = Some(c);
            }
        }
    }
    f.eclat = f.dernier.filter(|_| !acces.epilepsie).map_or(0.0, |c| {
        let d = v.centre.distance(c.ou) / PORTEE_LUMIERE;
        eclat((maintenant - c.instant) as f32) / (1.0 + d * d)
    });
    // En mode épilepsie, une lueur qui monte et s'éteint lentement.
    f.dans_le_nuage = f.au_loin.or(f.dernier).map_or(0.0, |c| {
        let age = ((maintenant - c.instant) as f32).max(0.0);
        match acces.epilepsie {
            true => 0.4 * trait_visible(age, true),
            false if f.au_loin.is_some() => (-age / 0.15).exp(),
            false => eclat(age),
        }
    });
    let gain = volumes.as_deref().copied().unwrap_or_default().gain(Canal::Ambiance);
    f.tonnerres.retain(|t| {
        if t.arrivee > maintenant {
            // L'heure a reculé : celui-là ne viendra plus.
            return t.arrivee - maintenant < f64::from(AUDIBLE / crate::grondement::SON);
        }
        let son = Tonnerre { distance: t.distance, graine: t.graine };
        let volume = Volume::Linear(son.gain() * gain);
        commands.spawn((AudioPlayer(sons.add(son)), PlaybackSettings { volume, ..PlaybackSettings::DESPAWN }));
        false
    });
}

/// Points d'un éclair de `haut` à `bas` : à chaque pas, le milieu de chaque segment s'écarte de lui, au hasard.
fn trace(haut: Vec3, bas: Vec3, graine: u64, pas: u32) -> Vec<Vec3> {
    let mut points = vec![haut, bas];
    for k in 0..pas {
        let mut suite = Vec::with_capacity(points.len() * 2);
        for (i, s) in points.windows(2).enumerate() {
            let tirage = |n: u64| part(graine ^ (u64::from(k) << 32 | (i as u64) << 2 | n)) - 0.5;
            let ecart = Vec3::new(tirage(0), tirage(1), 0.0) * 0.35 * s[0].distance(s[1]);
            suite.extend([s[0], s[0].midpoint(s[1]) + ecart]);
        }
        suite.push(bas);
        points = suite;
    }
    points
}

/// Trace l'éclair en cours, du nuage au sol, et ses branches, qui s'éteignent en l'air.
fn dessiner(
    (f, acces): (Res<Foudre>, Res<Accessibilite>),
    (state, vue, terrain): (Res<StateRes>, Res<VueRes>, Res<Terrain>),
    mut tronc: Gizmos<TraitFoudre>,
    mut branches: Gizmos,
) {
    let (Some(v), Some(c), Some(maintenant)) = (&vue.0, f.dernier, f.horloge) else { return };
    let alpha = trait_visible((maintenant - c.instant) as f32, acces.epilepsie);
    let m = &state.0.meteo;
    if alpha <= 0.0 || v.centre.distance(c.ou) > PERCE * m.visibilite() {
        return;
    }
    let bas = crate::app::sol(v, Some(&terrain), c.ou);
    let base = m.plafond_m().unwrap_or(BASE).clamp(BASES.0, BASES.1);
    let penche = [6, 7].map(|n| (part(c.graine.wrapping_add(n)) - 0.5) * 0.6 * base);
    let points = trace(bas + Vec3::new(penche[0], penche[1], base), bas, c.graine, 5);
    let couleur = |a: f32| Color::linear_rgba(0.85, 0.88, 1.0, a);
    for (n, depuis) in points.iter().skip(5).step_by(7).take(3).enumerate() {
        let cote = [0, 1].map(|k| (part(c.graine ^ ((n as u64 + 1) << 8 | k)) - 0.5) * base);
        let bout = depuis.lerp(bas, 0.45) + Vec3::new(cote[0], cote[1], 0.0);
        branches.linestrip(trace(*depuis, bout, c.graine.rotate_left(n as u32 + 1), 3), couleur(0.6 * alpha));
    }
    tronc.linestrip(points, couleur(alpha));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Heure (s) du premier éclair qui tombe après `avant` à moins de 2 km de `ici`, sous le plus fort des orages.
    pub(crate) fn tout_pres(avant: f64, ici: Pos) -> f64 {
        let heures = (0..48).map(|h| avant + f64::from(h) * 3600.0);
        let mut v = heures.flat_map(|t| chutes(t, t + 3600.0, ici, 1.0));
        v.find(|c| ici.distance(c.ou) < 2000.0).unwrap().instant
    }

    fn brest() -> Pos {
        let tile = TileId::from_zone(0, 150, 6830).unwrap();
        Pos { tile, local: [0.0; 2] }
    }

    /// Une heure d'orage : plus il est fort, plus il tonne ; image par image ou d'un coup, ce sont les mêmes éclairs.
    #[test]
    fn la_foudre_tombe_partout_la_meme() {
        let depart = 1_800_000_000.0;
        let heure = |force| chutes(depart, depart + 3600.0, brest(), force);
        let (faible, fort) = (heure(0.0), heure(1.0));
        assert!((40..200).contains(&faible.len()), "{}", faible.len());
        assert!((300..700).contains(&fort.len()), "{}", fort.len());
        assert!(faible.iter().all(|c| fort.contains(c)), "un orage qui forcit garde ses éclairs");
        let mut suivis = Vec::new();
        for k in 0..36_000 {
            let t = |k: i32| depart + f64::from(k) / 10.0;
            suivis.extend(chutes(t(k), t(k + 1), brest(), 1.0));
        }
        assert_eq!(suivis, fort);
        assert!(fort.iter().all(|c| brest().distance(c.ou) < 35_000.0));
        // Un joueur qui regarde la tile d'à côté voit les mêmes, aux bords près.
        let voisin = brest().offset([1000.0, 0.0]);
        let communs = chutes(depart, depart + 3600.0, voisin, 1.0).iter().filter(|c| fort.contains(c)).count();
        assert!(communs * 3 >= fort.len() * 2, "{communs} sur {}", fort.len());
    }

    /// Hausses de `f` de plus d'un dixième, chacune suivie d'une baisse, sur trois secondes.
    fn eclats(f: impl Fn(f32) -> f32) -> usize {
        let v: Vec<f32> = (-10..3000).map(|k| if k < 0 { 0.0 } else { f(k as f32 / 1000.0) }).collect();
        let (mut n, mut bas, mut haut) = (0, v[0], v[0]);
        for x in v {
            haut = haut.max(x);
            if haut - bas > 0.1 && haut - x > 0.1 {
                (n, bas, haut) = (n + 1, x, x);
            }
            bas = bas.min(x);
            if x <= bas {
                haut = x;
            }
        }
        n
    }

    /// Sous trois éclats par seconde sans le mode épilepsie, une seule lueur lente avec.
    #[test]
    fn jamais_trois_eclats_par_seconde() {
        assert_eq!(eclats(eclat), 2);
        assert!(2.0 / ECART < 3.0 && f64::from(SECOND_COUP) < ECART);
        assert_eq!(eclats(|t| trait_visible(t, true)), 1);
        let doux: Vec<f32> = (0..300).map(|k| trait_visible(k as f32 / 100.0, true)).collect();
        assert!(doux.windows(2).all(|x| (x[1] - x[0]).abs() < 0.01), "ni hausse ni baisse brusque");
        assert_eq!(trait_visible(TRAIT_DOUX.1, true), 0.0);
        assert_eq!(trait_visible(TRAIT, false), 0.0);
        assert_eq!((trait_visible(-0.1, false), trait_visible(-0.1, true)), (0.0, 0.0), "pas encore tombé");
    }

    #[test]
    fn un_eclair_va_du_nuage_au_sol() {
        let (haut, bas) = (Vec3::new(100.0, 0.0, 1200.0), Vec3::new(0.0, 0.0, 30.0));
        let t = trace(haut, bas, 7, 5);
        assert_eq!((t.len(), t.first(), t.last()), (33, Some(&haut), Some(&bas)));
        assert!(t.windows(2).all(|x| x[1].z < x[0].z), "il descend toujours");
        assert_ne!(t, trace(haut, bas, 8, 5));
    }

    #[test]
    fn les_orages_lointains_ont_leurs_eclairs() {
        let ici = Pos { tile: TileId { ix: 417, iy: 6421 }, local: [0.0; 2] };
        let orages = [ici.offset([5_000.0, 0.0]), ici.offset([0.0, 150_000.0])].map(|p| (p, 1.0));
        let v = chutes_au_loin(0.0, 3600.0, ici, orages.into_iter());
        assert!((8..=32).contains(&v.len()), "{}", v.len());
        assert!(v.iter().all(|c| c.ou.distance(orages[1].0) < 6_000.0), "celui d'ici a déjà les siens");
        // En deux fois, les mêmes.
        let mut deux = chutes_au_loin(0.0, 1234.5, ici, orages.into_iter());
        deux.extend(chutes_au_loin(1234.5, 3600.0, ici, orages.into_iter()));
        assert_eq!(v, deux);
    }
}
