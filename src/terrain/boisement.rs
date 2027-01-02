//! Arbres des tiles (B-04) : modèles et matériau communs, paliers selon la distance, morceaux
//! posés ou refaits, arbres brûlés (A-06), abattus par le souffle (G-05) ou dégagés par le génie
//! (B-05), vent et saisons (A-11). Les maillages sont dans [`crate::arbres`].

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use beta1_common::affichage::saisons::Saison as Annee;
use beta1_common::catalogue::Essence;
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::FeuTile;
use bevy::prelude::*;

use super::maillage::{Cadre, Travail, Travaux, image_grain, mesh, placer};
use super::{ModelesArbres, Terrain, Tuile};
use crate::app::{CameraPrincipale, VueRes};
use crate::arbres::{self, Instance, Palier, Tenue};
use crate::batiments::gravats::Eboulis;
use crate::grain::Tableau;
use crate::modeles_arbres::{self, Modeles};
use crate::relief;
use crate::rendu::{MatArbre, Saison, Saisons, Vent};
use crate::saisons;
use crate::state::StateRes;
use crate::vue::Vue;

/// Arbres en instances des modèles complets sous cette distance de la caméra au centre
/// du morceau (m), et retour plus loin (hystérésis).
const ARBRES_PROCHE: (f32, f32) = (130.0, 155.0);
/// En instances des modèles simplifiés sous cette distance (m).
const ARBRES_PRES: (f32, f32) = (220.0, 270.0);
/// Niveau 2 des modèles pour l'étage dominant seul sous cette distance (m) :
/// environ 60 000 sommets par morceau de forêt fermée, le palier le plus lourd.
const ARBRES_MOYEN: (f32, f32) = (400.0, 450.0);
/// Silhouettes de l'étage dominant sous cette distance (m), au plus jusqu'à celle des arbres.
const ARBRES_LOIN: (f32, f32) = (2500.0, 2700.0);
/// Un dominant sur cinq jusqu'à la distance des arbres des réglages, et oubli 400 m plus loin.
const RETOUR_HORIZON: f32 = 400.0;
/// Coût d'une instance d'arbre dans le budget de sommets : son modèle est déjà
/// sur le GPU, mais chaque instance est une entité à créer et à préparer.
const COUT_INSTANCE: usize = 40;
/// Temps passé par image à coucher des arbres, au plus : une tile entière à la fois, au moins une.
const BUDGET_SOUFFLES: Duration = Duration::from_millis(4);
/// Un arbre abattu met ce temps à tomber (s).
const DUREE_CHUTE: f32 = 1.6;
/// Écart de vent (m/s) qui ne se voit pas dans les arbres.
const ECART_VENT: f32 = 0.05;
/// Le feuillage suit la date une fois par heure du monde (ms).
const PAS_SAISON: i64 = 3_600_000;

/// Matériau des arbres, créé au premier appel : un seul, que le vent plie.
pub(super) fn materiau(t: &mut Terrain, mats: &mut Assets<MatArbre>) -> Handle<MatArbre> {
    t.mat_arbres
        .get_or_insert_with(|| {
            mats.add(MatArbre {
                // Feuillage découpé : transparence en tout ou rien (ombres comprises), les
                // deux faces des cartes ; sans `double_sided`, la normale d'enveloppe n'est
                // pas retournée sur la face arrière (la houppe s'éclaire comme un volume).
                base: StandardMaterial {
                    base_color: Color::WHITE,
                    perceptual_roughness: 0.9,
                    reflectance: 0.2,
                    alpha_mode: AlphaMode::Mask(0.5),
                    cull_mode: None,
                    ..default()
                },
                extension: Vent::default(),
            })
        })
        .clone()
}

/// Modèles et textures reçus, s'ils vont ensemble ; l'un absent, ou des textures qui ne vont
/// pas avec les modèles : pas d'arbres.
fn assortis(modeles: Option<Modeles>, textures: Option<Tableau>) -> Option<(Modeles, Tableau)> {
    let (m, tab) = (modeles?, textures?);
    if tab.couches as usize == m.genres.len() && tab.cote == m.cote {
        return Some((m, tab));
    }
    warn!(
        "{} : {} couches de {} px, les modèles en attendent {} de {} : pas d'arbres",
        modeles_arbres::CHEMIN_TEXTURES,
        tab.couches,
        tab.cote,
        m.genres.len(),
        m.cote
    );
    None
}

/// Prépare les modèles et les textures des arbres, ensemble, une fois les deux reçus : le catalogue l'est
/// aussi, il a semé les arbres.
pub(super) fn preparer(
    t: &mut Terrain,
    materiau: &Handle<MatArbre>,
    mats: &mut Assets<MatArbre>,
    meshes: &mut Assets<Mesh>,
    images: &mut Assets<Image>,
) {
    if t.arbres_recus.is_none() || t.textures_arbres_recues.is_none() {
        return;
    }
    let Some(vegetation) = &t.vegetation else { return };
    let tenues = vegetation.tenues();
    let (modeles, textures) = (t.arbres_recus.take().flatten(), t.textures_arbres_recues.take().flatten());
    t.modeles_arbres = Some(assortis(modeles, textures).map(|(modeles, tab)| {
        if let Some(mut mat) = mats.get_mut(materiau) {
            mat.extension.textures = Some(images.add(image_grain(tab)));
        }
        let mut maille = |n: &modeles_arbres::Niveau, tenue: Tenue| meshes.add(mesh_modele(n, tenue));
        let meshes = modeles.modeles.iter().map(|m| {
            // Un arbre mort garde la tenue d'un feuillu : ses modèles servent à toutes les essences.
            let tenue = tenues.get(usize::from(m.code)).copied().unwrap_or(tenues[Essence::Feuillu as usize]);
            [0, 1].map(|n| maille(&m.niveaux[n], tenue))
        });
        ModelesArbres { meshes: meshes.collect(), tenues, modeles }
    }));
}

/// Feu (A-06) : arbres des cases brûlées, d'après le dernier état reçu de chaque tile.
pub(super) fn bruler(t: &mut Terrain, feux: &BTreeMap<TileId, FeuTile>) {
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { foret: Some(foret), .. } = tuile else { continue };
        let Some(f) = feux.get(id) else { continue };
        let n = f.brulees.len();
        if n != foret.brulees_vues {
            foret.brulees_vues = n;
            foret.bruler(|k| f.brulees.contient(k));
        }
    }
}

/// Souffle (G-05) et déblaiement (B-05) : arbres couchés puis dégagés, d'après le dernier état reçu de
/// chaque tile.
pub(super) fn abattre(state: Res<StateRes>, mut terrain: ResMut<Terrain>) {
    let t = &mut *terrain;
    let Some(vegetation) = &t.vegetation else { return };
    let eboulis = Eboulis { etalement: None, degagees: state.0.deblayees.clone() };
    let debut = Instant::now();
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { foret: Some(foret), .. } = tuile else { continue };
        let souffles = state.0.souffles.get(id).map_or(&[][..], |s| &s[..]);
        foret.coucher(souffles, &vegetation.essences);
        foret.degager(&eboulis, &vegetation.essences);
        if debut.elapsed() > BUDGET_SOUFFLES {
            return;
        }
    }
}

/// Un arbre qu'on voit tomber : sa pose au sol, et depuis quand il tombe (s).
#[derive(Component)]
pub(super) struct Tombe {
    instance: Instance,
    age: f32,
}

/// Les arbres abattus tombent, de plus en plus vite.
pub(super) fn tomber(
    mut commands: Commands,
    temps: Res<Time>,
    mut arbres: Query<(Entity, &mut Transform, &mut Tombe)>,
) {
    for (e, mut tr, mut a) in &mut arbres {
        a.age += temps.delta_secs();
        let part = (a.age / DUREE_CHUTE).min(1.0);
        *tr = pose(&a.instance, part * part);
        if part >= 1.0 {
            commands.entity(e).remove::<Tombe>();
        }
    }
}

/// Place d'une instance, à la part `part` de sa chute si elle est couchée.
fn pose(i: &Instance, part: f32) -> Transform {
    let bascule = i.chute.map_or(Quat::IDENTITY, |c| {
        Quat::from_axis_angle(Vec3::new(-c.sens[1], c.sens[0], 0.0).normalize_or(Vec3::Y), c.angle * part)
    });
    Transform {
        translation: Vec3::from(i.pied),
        rotation: bascule * Quat::from_rotation_z(i.rotation),
        scale: Vec3::from(i.echelle),
    }
}

/// Maillage d'un niveau d'un modèle d'arbre (instances) : pied à l'origine,
/// hauteur 1 ; tenue de son essence, couche de texture et carte dans sa couleur ([`arbres::couleur`]) ; poids de flexion
/// (uv_b.x) = hauteur du sommet, phase (uv_b.y) nulle (le shader la tire de la
/// position de l'instance).
fn mesh_modele(n: &modeles_arbres::Niveau, tenue: Tenue) -> Mesh {
    let lire = |v: &[f32], k: usize| v.get(k).copied().unwrap_or(0.0);
    mesh(relief::Maillage {
        positions: n.positions.clone(),
        normales: n.normales.clone(),
        couleurs: (n.couches.iter().enumerate())
            .map(|(k, &c)| arbres::couleur(tenue, f32::from(c), lire(&n.cartes, k), lire(&n.ombres, k)))
            .collect(),
        uv: n.uv.clone(),
        uv_b: n.positions.iter().map(|p| [p[2].clamp(0.0, 1.0), 0.0]).collect(),
        indices: n.indices.clone(),
    })
}

/// Palier voulu d'un morceau à la distance `d`, avec hystérésis : on ne
/// repasse au palier plus fin, ou on ne garde le palier actuel, qu'un peu plus loin.
fn palier(d: f32, present: Option<Palier>) -> Option<Palier> {
    let horizon = crate::options::arbres_m();
    let loin = (ARBRES_LOIN.0.min(horizon), ARBRES_LOIN.1.min(horizon + RETOUR_HORIZON / 2.0));
    let part = crate::options::part_des_modeles();
    let reduit = |(entree, sortie): (f32, f32)| (entree * part, sortie * part);
    let paliers = [
        (Palier::Proche, reduit(ARBRES_PROCHE)),
        (Palier::Pres, reduit(ARBRES_PRES)),
        (Palier::Moyen, reduit(ARBRES_MOYEN)),
        (Palier::Loin, loin),
    ];
    let garde =
        |&&(p, (entree, sortie)): &&(Palier, (f32, f32))| d < entree || (d < sortie && present.is_some_and(|x| x <= p));
    if let Some(&(p, _)) = paliers.iter().find(garde) {
        Some(p)
    } else if d < horizon || (present.is_some() && d < horizon + RETOUR_HORIZON) {
        Some(Palier::Horizon)
    } else {
        None
    }
}

/// Arbres : morceaux posés selon leur distance à la caméra (instances,
/// enveloppes, enveloppes simples, rien), cachés sur la carte et le globe ;
/// ceux à refaire vont dans `travaux`. Rien tant que les modèles ne sont pas là.
pub(super) fn boiser(
    commands: &mut Commands,
    cadre: Cadre,
    t: &mut Terrain,
    meshes: &mut Assets<Mesh>,
    poses: &mut Query<(&mut Transform, &mut Visibility), Without<CameraPrincipale>>,
    travaux: &mut Travaux,
) {
    let Some(Some(_)) = &t.modeles_arbres else { return };
    let Cadre { v, visible, camera } = cadre;
    for (id, tuile) in &mut t.tiles {
        let Tuile::Prete { sol, niveau, foret: Some(foret), arbres_faits, .. } = tuile else { continue };
        let c = v.monde(Pos { tile: *id, local: [0.0, 0.0] });
        for (k, fait) in arbres_faits.iter_mut().enumerate() {
            if foret.morceaux[k].is_empty() {
                continue;
            }
            let m = arbres::centre_morceau(k);
            let centre = Vec3::new(c[0] + m[0], c[1] + m[1], sol.altitude(m));
            let d = camera.distance(centre);
            let present = fait.as_ref().map(|f| f.2);
            let voulu = if !visible || niveau.is_none() { None } else { palier(d, present) };
            if !visible && present.is_some() {
                // Globe ou carte : cachés, gardés pour le retour au sol.
                if let Some((e, ..)) = fait
                    && let Ok((_, mut vis)) = poses.get_mut(*e)
                {
                    vis.set_if_neq(Visibility::Hidden);
                }
                continue;
            }
            match (present, voulu) {
                (Some(_), None) => {
                    if let Some((e, h, _)) = fait.take() {
                        commands.entity(e).despawn();
                        if let Some(h) = h {
                            meshes.remove(&h);
                        }
                    }
                }
                (p, Some(pv)) if p != Some(pv) => travaux.push((1, d, Travail::Arbres(*id, k, pv))),
                // Des arbres y ont brûlé, y sont tombés ou en ont été dégagés : refait au même palier.
                (Some(p), Some(_)) if foret.sales[k] => travaux.push((1, d, Travail::Arbres(*id, k, p))),
                _ => {}
            }
            if let Some((e, ..)) = fait
                && let Ok((mut tr, mut vis)) = poses.get_mut(*e)
            {
                placer(&mut tr, c);
                vis.set_if_neq(Visibility::Inherited);
            }
        }
    }
}

/// Pose le morceau `k` d'arbres de la tile `id` au palier `palier` ; rend son
/// coût en sommets (les instances comptées pour [`COUT_INSTANCE`] chacune).
#[allow(clippy::too_many_arguments)]
pub(super) fn faire_arbres(
    commands: &mut Commands,
    v: &Vue,
    t: &mut Terrain,
    id: TileId,
    k: usize,
    palier: Palier,
    materiau: &Handle<MatArbre>,
    meshes: &mut Assets<Mesh>,
) -> usize {
    let Terrain { tiles, modeles_arbres, .. } = t;
    let Some(Some(modeles)) = modeles_arbres else { return 0 };
    let Some(Tuile::Prete { sol, foret: Some(foret), arbres_faits, .. }) = tiles.get_mut(&id) else { return 0 };
    let c = v.monde(Pos { tile: id, local: [0.0, 0.0] });
    let e = match &arbres_faits[k] {
        Some((e, ..)) => *e,
        // Visibility explicite : au palier proche, l'entité n'a pas de maillage
        // (qui l'apporterait) mais porte les instances, qui en héritent.
        None => commands
            .spawn((MeshMaterial3d(materiau.clone()), Transform::from_xyz(c[0], c[1], 0.0), Visibility::default()))
            .id(),
    };
    let ancien = arbres_faits[k].as_mut().and_then(|f| f.1.take());
    // Instances du palier précédent : remplacées en même temps que le maillage.
    commands.entity(e).despawn_related::<Children>();
    let mut cout = 0;
    let nouveau = if palier <= Palier::Pres {
        let inst = foret.instances(k, sol, palier, &modeles.modeles);
        cout = inst.len() * COUT_INSTANCE;
        commands.entity(e).remove::<Mesh3d>().with_children(|parent| {
            for i in inst {
                let Some(h) = modeles.meshes.get(i.modele as usize) else { continue };
                let (mesh, mat) = (Mesh3d(h[i.niveau as usize].clone()), MeshMaterial3d(materiau.clone()));
                if i.tombe {
                    parent.spawn((mesh, mat, pose(&i, 0.0), Tombe { instance: i, age: 0.0 }));
                } else {
                    parent.spawn((mesh, mat, pose(&i, 1.0)));
                }
            }
        });
        None
    } else {
        let m = foret.mailler(k, sol, palier, &modeles.modeles, &modeles.tenues);
        if m.indices.is_empty() {
            // Rien à ce palier (au loin, un morceau de sous-étage seul) : pas de maillage vide.
            commands.entity(e).remove::<Mesh3d>();
            None
        } else {
            cout = m.positions.len();
            let h = meshes.add(mesh(m));
            // Le nouveau maillage remplace l'ancien sur la même entité : pas de trou d'une image.
            commands.entity(e).insert(Mesh3d(h.clone()));
            // À l'horizon, pas d'ombre : la passe d'ombre coûterait autant que l'image.
            if palier == Palier::Horizon {
                commands.entity(e).insert(bevy::light::NotShadowCaster);
            } else {
                commands.entity(e).remove::<bevy::light::NotShadowCaster>();
            }
            Some(h)
        }
    };
    if let Some(h) = ancien {
        meshes.remove(&h);
    }
    arbres_faits[k] = Some((e, nouveau, palier));
    foret.dessine(k);
    cout
}

/// Vent du centre de la vue, dans le repère du rendu (xy, m/s, sens où va l'air), et ses rafales (z).
#[derive(Resource, Default)]
pub(super) struct VentDuRendu(pub Vec4);

/// Vent des arbres : celui du centre de la vue, tourné dans le repère du rendu. Le nord y tourne à peine quand la caméra
/// avance : le matériau ne change que si le vent se voit autrement.
pub(super) fn souffler(
    etat: Res<StateRes>,
    vue: Res<VueRes>,
    terrain: Res<Terrain>,
    mut souffle: ResMut<VentDuRendu>,
    mut mats: ResMut<Assets<MatArbre>>,
) {
    let (Some(v), Some(h)) = (&vue.0, &terrain.mat_arbres) else { return };
    let Some(g) = beta1_common::geodesie::geo_de(v.centre) else { return };
    let (est, nord) = crate::ciel::repere(v.centre.tile.zone(), g);
    let m = etat.0.meteo;
    let [u, w] = m.vent_ms();
    let vent = Vec4::new(u * est[0] + w * nord[0], u * est[1] + w * nord[1], m.rafales_ms(), 0.0);
    souffle.0 = vent;
    if let Some(mut mat) = mats.get_mut(h)
        && mat.extension.vent.distance(vent) > ECART_VENT
    {
        mat.extension.vent = vent;
    }
}

/// Saison déjà donnée aux arbres : leur matériau, le moment, l'affichage du serveur.
type SaisonFaite = (AssetId<MatArbre>, i64, [u8; 32]);

/// Feuillage de la saison (A-11), à la date du monde, selon l'affichage du serveur.
pub(super) fn saisonner(
    etat: Res<StateRes>,
    terrain: Res<Terrain>,
    mut mats: ResMut<Assets<MatArbre>>,
    mut fait: Local<Option<SaisonFaite>>,
) {
    let (Some(Some(m)), Some(h)) = (&terrain.modeles_arbres, &terrain.mat_arbres) else { return };
    let (Some(a), Some(ms)) = (&etat.0.affichage, etat.0.heure(0.0)) else { return };
    let voulu = Some((h.id(), ms.div_euclid(PAS_SAISON), a.hash()));
    if *fait == voulu {
        return;
    }
    let Some(mut mat) = mats.get_mut(h) else { return };
    mat.extension.saisons = saisons_du(&m.modeles, a.saisons(), crate::ciel::jour_de_l_annee(ms));
    *fait = voulu;
}

/// Saison de chaque couche de texture des modèles au jour `jour` de l'année, selon celles des arbres.
fn saisons_du(modeles: &Modeles, annees: &[Annee], jour: f32) -> Saisons {
    let mut s = Saisons::default();
    for c in modeles.caducs() {
        if let (Some(f), Some(ligne)) =
            (saisons::feuillage(annees, c.nom, jour), s.couches.get_mut(usize::from(c.couche)))
        {
            let [rameaux, houppe] = c.hiver.map(f32::from);
            let teinte = Vec3::from(f.teinte).extend(f.prises);
            *ligne = Saison { teinte, chute: Vec4::new(f.tombees, rameaux, houppe, 0.0) };
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paliers_avec_hysteresis() {
        assert_eq!(palier(100.0, None), Some(Palier::Proche));
        assert_eq!(palier(150.0, Some(Palier::Proche)), Some(Palier::Proche));
        assert_eq!(palier(150.0, None), Some(Palier::Pres));
        assert_eq!(palier(240.0, Some(Palier::Proche)), Some(Palier::Pres));
        // Entre l'entrée et la sortie d'un palier, on garde le palier présent.
        assert_eq!(palier(240.0, None), Some(Palier::Moyen));
        assert_eq!(palier(240.0, Some(Palier::Pres)), Some(Palier::Pres));
        assert_eq!(palier(300.0, Some(Palier::Pres)), Some(Palier::Moyen));
        assert_eq!(palier(430.0, Some(Palier::Moyen)), Some(Palier::Moyen));
        assert_eq!(palier(430.0, Some(Palier::Loin)), Some(Palier::Loin));
        assert_eq!(palier(2600.0, Some(Palier::Loin)), Some(Palier::Loin));
        assert_eq!(palier(2600.0, None), Some(Palier::Horizon));
        let horizon = crate::options::arbres_m();
        assert_eq!(palier(horizon + 100.0, None), None);
        assert_eq!(palier(horizon + 100.0, Some(Palier::Horizon)), Some(Palier::Horizon));
        assert_eq!(palier(horizon + RETOUR_HORIZON, Some(Palier::Horizon)), None);
    }

    #[test]
    fn un_arbre_tombe_dans_le_sens_du_souffle() {
        let chute = Some(arbres::Chute { sens: [0.6, 0.8], angle: 1.45 });
        let i = Instance {
            modele: 0,
            niveau: 0,
            pied: [10.0, 20.0, 5.0],
            rotation: 1.0,
            echelle: [8.0, 8.0, 10.0],
            chute,
            tombe: true,
        };
        let cime = |part| pose(&i, part).transform_point(Vec3::Z) - Vec3::from(i.pied);
        assert!(cime(0.0).distance(Vec3::new(0.0, 0.0, 10.0)) < 1e-4, "debout au départ");
        let fin = cime(1.0);
        assert!((fin.x / fin.y - 0.75).abs() < 1e-3 && fin.x > 5.0 && fin.z < 1.3, "{fin}");
        // Debout, sans chute : la place d'avant.
        let debout = Instance { chute: None, ..i };
        assert_eq!(pose(&debout, 1.0).rotation, Quat::from_rotation_z(1.0));
    }

    #[test]
    fn seules_les_essences_caduques_ont_une_saison() {
        let lire = |b: Vec<u8>| Modeles::lire(&b).unwrap();
        let v2 = modeles_arbres::tests::fichier_noms(&[(0, "chene")]);
        let annees = [saisons::tests::chene()];
        let tombees =
            |m: &Modeles, jour| saisons_du(m, &annees, jour).couches.map(|c| (c.chute.y >= 0.0).then_some(c.chute.x));
        // Couches d'hiver absentes : tout reste en feuilles.
        assert!(tombees(&lire(v2.clone()), 0.0).iter().all(Option::is_none));
        let m = lire(modeles_arbres::tests::en_v3(&v2, [2, 3]));
        let hiver = tombees(&m, 0.0);
        assert!(hiver[1].is_some_and(|t| t > 1.0), "{:?}", hiver[1]);
        assert_eq!(hiver.iter().flatten().count(), 1, "ni l'écorce ni les couches d'hiver");
        assert!(tombees(&m, 200.0)[1].is_some_and(|t| t < 0.0));
        let sapin = modeles_arbres::tests::en_v3(&modeles_arbres::tests::fichier_noms(&[(1, "sapin")]), [2, 3]);
        assert!(tombees(&lire(sapin), 0.0).iter().all(Option::is_none));
    }

    #[test]
    fn modeles_et_textures_assortis() {
        // Modèles d'essai : deux couches de 4 px.
        let modeles = || Modeles::lire(&modeles_arbres::tests::fichier(&[0])).ok();
        let tab = |couches, cote| Some(Tableau { cote, couches, niveaux: 1, octets: Vec::new() });
        assert!(assortis(modeles(), tab(2, 4)).is_some());
        assert!(assortis(modeles(), tab(3, 4)).is_none(), "autre nombre de couches");
        assert!(assortis(modeles(), tab(2, 8)).is_none(), "autre taille");
        assert!(assortis(modeles(), None).is_none() && assortis(None, tab(2, 4)).is_none());
    }
}
