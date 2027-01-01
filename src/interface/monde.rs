//! Retours de l'affichage Commandement dans le monde : crochets autour de la
//! sélection, symbole APP-6 au-dessus, trajet vers le but en pointillés,
//! repère d'arrivée avec sa distance et sa durée.

use bevy::prelude::*;

use super::Affichage;
use crate::app::{CameraPrincipale, GlobeRes, SelectionRes, StateRes, VueRes, sol};
use crate::charte::{AMI, CUIVRE, KO, PANNEAU, PAPIER, Style, cacher};
use crate::commandement::{self, OrdreEnCours};
use crate::itineraires::Route;
use crate::liseres;
use crate::options::elements::{Element, facteur};
use crate::symboles::{Symbole, Symboles};
use crate::terrain::Terrain;

#[derive(Component)]
pub struct EtiquetteArrivee;
#[derive(Component)]
pub struct SymboleGroupe;

/// Taille du symbole du groupe choisi (px d'interface).
const SYMBOLE: Vec2 = Vec2::new(40.0, 28.0);

/// Crée les nœuds à la première image, puis les place.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn dessiner(
    mut commands: Commands,
    a: Res<Affichage>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    state: Res<StateRes>,
    sel: Res<SelectionRes>,
    terrain: Res<Terrain>,
    symboles: Res<Symboles>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<CameraPrincipale>>,
    mut etiquette: Query<(&mut Node, &Children), (With<EtiquetteArrivee>, Without<SymboleGroupe>)>,
    mut symbole: Query<(&mut Node, &mut ImageNode), (With<SymboleGroupe>, Without<EtiquetteArrivee>)>,
    mut textes: Query<&mut Text>,
    mut barres: MessageReader<crate::actions::BarresPlacees>,
    mut fait: Local<bool>,
    mut gizmos: Gizmos,
) {
    if !*fait {
        *fait = true;
        poser_noeuds(&mut commands);
        return;
    }
    let (Some(v), Ok((cam, gt)), Ok(f)) = (&vue.0, cameras.single(), fenetres.single()) else { return };
    let s = &state.0;
    let (unites, aeronefs) = (sel.connues.unites(&s.unites), sel.connues.aeronefs(&s.aeronefs));
    let rien = *a != Affichage::Commandement || globe.actif() || sel.selection.0.is_empty();
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let centre = commandement::centre(&sel.selection, &unites, &aeronefs);
    let (Some(centre), false) = (centre, rien) else {
        for (mut n, _) in &mut etiquette {
            cacher(&mut n);
        }
        for (mut n, _) in &mut symbole {
            cacher(&mut n);
        }
        return;
    };
    let px_m = v.echelle; // mètres par pixel au point visé
    // Crochets autour de la sélection (au sol, sur son emprise).
    let points: Vec<Vec3> = unites
        .iter()
        .filter(|u| sel.selection.0.contains(&u.numero))
        .map(|u| u.pos)
        .chain(aeronefs.iter().filter(|a| sel.selection.0.contains(&a.numero)).map(|a| a.pos))
        .map(|p| sol(v, relief, p))
        .collect();
    let marge = (10.0 * px_m).max(2.0);
    let (mut bas, mut haut) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    for p in &points {
        bas = bas.min(p.truncate());
        haut = haut.max(p.truncate());
    }
    let (bas, haut) = (bas - Vec2::splat(marge), haut + Vec2::splat(marge));
    let z = points.iter().map(|p| p.z).fold(f32::MIN, f32::max);
    // Bras des crochets : un quart du petit côté, entre 6 et 24 px à l'écran.
    let bras = ((haut - bas).min_element() * 0.25).clamp(6.0 * px_m, 24.0 * px_m);
    for (coin, dx, dy) in [
        (bas, 1.0, 1.0),
        (Vec2::new(haut.x, bas.y), -1.0, 1.0),
        (haut, -1.0, -1.0),
        (Vec2::new(bas.x, haut.y), 1.0, -1.0),
    ] {
        let c = coin.extend(z);
        gizmos.line(c, c + Vec3::new(dx * bras, 0.0, 0.0), PAPIER);
        gizmos.line(c, c + Vec3::new(0.0, dy * bras, 0.0), PAPIER);
    }
    // Symbole APP-6 au-dessus du groupe.
    let principal = commandement::cartes(
        &sel.selection,
        &unites,
        &aeronefs,
        (s.catalogue.as_ref(), s.affichage.as_ref()),
        &sel.textes.clone().unwrap_or_default(),
    )
    .into_iter()
    .max_by_key(|k| k.nombre)
    .map_or(Symbole::Infanterie, |k| k.symbole);
    let choisies: Vec<u32> = sel.selection.0.iter().copied().collect();
    let joueur = s.verrous.couleur_commune(&choisies);
    let c3 = sol(v, relief, centre);
    let barres = barres.read().last().map_or(&[][..], |b| &b.0[..]);
    for (mut n, mut img) in &mut symbole {
        match cam.world_to_viewport(gt, c3) {
            Ok(e) => {
                // Écran (pixels de la fenêtre) vers l'interface, à l'échelle générale, comme les barres.
                let (k, f) = (crate::accessibilite::echelle_ui(), facteur(Element::Icones));
                let taille = SYMBOLE * f;
                let dessus = e.y - ((haut.y - bas.y) / px_m / 2.0).min(200.0);
                let coin = Vec2::new(e.x / k - taille.x / 2.0, dessus / k - 18.0 - taille.y);
                let coin = crate::actions::degager(barres, coin, taille);
                crate::charte::placer(&mut n, coin / f);
                if let Some(h) = symboles.de(principal, joueur)
                    && img.image != *h
                {
                    img.image = h.clone();
                }
            }
            Err(_) => cacher(&mut n),
        }
    }
    // Circuits des aéronefs choisis en patrouille, et leurs axes de frappe.
    for c in aeronefs.iter().filter(|a| sel.selection.0.contains(&a.numero)).filter_map(|a| a.patrouille) {
        circuit(&mut gizmos, v, relief, &c, AMI);
    }
    for (de, a) in aeronefs.iter().filter(|a| sel.selection.0.contains(&a.numero)).filter_map(|a| a.frappe) {
        axe_de_frappe(&mut gizmos, v, relief, de, a, CUIVRE, 12.0 * px_m);
    }
    // Trajet et arrivée.
    let ordre = commandement::ordre_en_cours(&sel.selection, &unites, &aeronefs, s.catalogue.as_ref(), &s.itineraires);
    let Some(OrdreEnCours::Rejoindre { but, distance, secondes, route }) = ordre else {
        for (mut n, _) in &mut etiquette {
            cacher(&mut n);
        }
        return;
    };
    let (b, mat) = dessiner_trajet(&mut gizmos, v, relief, (c3, centre, but), &route, px_m);
    for (mut n, enfants) in &mut etiquette {
        match cam.world_to_viewport(gt, b + mat) {
            Ok(e) => {
                let k = crate::accessibilite::echelle_de(Element::Etiquettes);
                crate::charte::placer(&mut n, e / k + Vec2::new(22.0, -12.0));
                let t = format!("Arrivée · {}", commandement::trajet(distance, secondes, &route));
                if let Some(&e) = enfants.first()
                    && let Ok(mut x) = textes.get_mut(e)
                    && x.0 != t
                {
                    x.0 = t;
                }
            }
            Err(_) => cacher(&mut n),
        }
    }
}

/// Nœuds de l'interface posés à la première image : l'étiquette d'arrivée et le symbole du
/// groupe choisi, cachés.
fn poser_noeuds(commands: &mut Commands) {
    commands.spawn((
        EtiquetteArrivee,
        Element::Etiquettes,
        Node {
            position_type: PositionType::Absolute,
            padding: UiRect::axes(px(8), px(2)),
            border: UiRect::all(px(1)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(PANNEAU),
        BorderColor::all(AMI),
        // Sous les panneaux.
        GlobalZIndex(-1),
        children![(Text::new(""), Style::Texte(18.0), TextColor(PAPIER))],
    ));
    commands.spawn((
        SymboleGroupe,
        Element::Icones,
        ImageNode::default(),
        GlobalZIndex(-1),
        Node {
            position_type: PositionType::Absolute,
            width: px(SYMBOLE.x),
            height: px(SYMBOLE.y),
            display: Display::None,
            ..default()
        },
    ));
}

/// Trajet vers `but` de la sélection au point `c3` (`centre` au sol), en pointillés : son
/// itinéraire réel, ou à vol d'oiseau tant qu'il n'est pas connu ; puis le drapeau d'arrivée.
/// Rend le pied et le haut du mât du drapeau.
fn dessiner_trajet(
    gizmos: &mut Gizmos,
    v: &crate::vue::Vue,
    relief: Option<&Terrain>,
    (c3, centre, but): (Vec3, beta1_common::geo::Pos, beta1_common::geo::Pos),
    route: &Route,
    px_m: f32,
) -> (Vec3, Vec3) {
    let b = sol(v, relief, but);
    // Itinéraire réel de la plus longue à arriver ; à vol d'oiseau tant qu'il n'est pas connu.
    match route {
        Route::Reelle(r) => pointilles(gizmos, v, relief, &r.trace, 8.0 * px_m, AMI),
        Route::Aucune => pointilles(gizmos, v, relief, &[centre, but], 8.0 * px_m, KO),
        Route::Droite | Route::Calcul => {
            let longueur = (b - c3).length();
            let pas = pas_de_trait(8.0 * px_m, longueur);
            if longueur > pas {
                let dir = (b - c3) / longueur;
                let mut t = 0.0;
                while t < longueur {
                    let fin = (t + pas).min(longueur);
                    gizmos.line(c3 + dir * t, c3 + dir * fin, AMI);
                    t += 2.0 * pas;
                }
            }
        }
    }
    let r = (12.0 * px_m).max(2.0);
    gizmos.circle(Isometry3d::from_translation(b), r, AMI).resolution(24);
    gizmos.circle(Isometry3d::from_translation(b), r * 0.55, AMI).resolution(16);
    let mat = Vec3::Z * 36.0 * px_m;
    gizmos.line(b, b + mat, PAPIER);
    let drapeau = [b + mat, b + mat * 0.65 + Vec3::X * 18.0 * px_m, b + mat * 0.3];
    gizmos.linestrip([drapeau[0], drapeau[1], drapeau[2]], AMI);
    (b, mat)
}

/// Traits au plus d'un itinéraire en pointillés : au-delà, ils s'allongent.
const MAX_TRAITS: f32 = 2_000.0;

/// Longueur (m) des traits et des blancs d'une ligne de `longueur` m : `voulu`, ou plus pour en dessiner [`MAX_TRAITS`]
/// au plus, vue de près et longue de centaines de kilomètres.
fn pas_de_trait(voulu: f32, longueur: f32) -> f32 {
    voulu.max(longueur / (2.0 * MAX_TRAITS))
}

/// Polyligne `trace` en pointillés posés sur le sol, traits de `pas` m (allongés pour en
/// dessiner [`MAX_TRAITS`] au plus) ; les traits suivent les coudes.
pub(super) fn pointilles(
    gizmos: &mut Gizmos,
    v: &crate::vue::Vue,
    relief: Option<&Terrain>,
    trace: &[beta1_common::geo::Pos],
    pas: f32,
    couleur: Color,
) {
    let longueur: f32 = trace.windows(2).map(|w| w[0].distance(w[1])).sum();
    let pas = pas_de_trait(pas, longueur);
    if pas <= 0.0 {
        return;
    }
    // Abscisse le long de la polyligne ; un trait sur deux est dessiné.
    let mut s0 = 0.0;
    for w in trace.windows(2) {
        let l = w[0].distance(w[1]);
        if l <= 0.0 {
            continue;
        }
        let u = w[0].vector_to(w[1]);
        let a = |t: f32| sol(v, relief, w[0].offset([u[0] * t / l, u[1] * t / l]));
        // Premier bord de trait ou de blanc après s0 sur ce segment.
        let mut t = 0.0;
        while t < l {
            let rang = ((s0 + t) / pas).floor();
            // Toujours en avant, même quand l'arrondi ramène le bord sur t.
            let fin = ((rang + 1.0) * pas - s0).max(t + 1e-3).min(l);
            if rang as i64 % 2 == 0 {
                liseres::trait_(gizmos, v, a(t), a(fin), couleur);
            }
            t = fin;
        }
        s0 += l;
    }
}

/// Circuit de patrouille en pointillés au sol, 96 morceaux sur deux.
pub fn circuit(
    gizmos: &mut Gizmos,
    v: &crate::vue::Vue,
    relief: Option<&Terrain>,
    c: &beta1_common::protocol::Patrouille,
    couleur: Color,
) {
    const N: usize = 192;
    for k in (0..N).step_by(2) {
        let a = sol(v, relief, c.point(k as f32 / N as f32));
        let b = sol(v, relief, c.point((k + 1) as f32 / N as f32));
        liseres::trait_(gizmos, v, a, b, couleur);
    }
}

/// Axe de frappe au sol : la droite, une croix sur le premier et le dernier point visés.
pub fn axe_de_frappe(
    gizmos: &mut Gizmos,
    v: &crate::vue::Vue,
    relief: Option<&Terrain>,
    de: beta1_common::geo::Pos,
    a: beta1_common::geo::Pos,
    couleur: Color,
    r: f32,
) {
    let (p, q) = (sol(v, relief, de), sol(v, relief, a));
    liseres::trait_(gizmos, v, p, q, couleur);
    for c in [p, q] {
        for d in [Vec3::X + Vec3::Y, Vec3::X - Vec3::Y] {
            liseres::trait_(gizmos, v, c - d * r, c + d * r, couleur);
        }
    }
}

/// Cercle au sol de centre `c` et de rayon `r` (m), en `n` segments.
pub(super) fn cercle_au_sol(
    gizmos: &mut Gizmos,
    v: &crate::vue::Vue,
    relief: Option<&Terrain>,
    c: beta1_common::geo::Pos,
    r: f32,
    couleur: Color,
) {
    let n = 128;
    let points: Vec<Vec3> = (0..=n)
        .map(|k| {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            sol(v, relief, c.offset([r * a.cos(), r * a.sin()]))
        })
        .collect();
    liseres::suite(gizmos, v, points, couleur);
}

/// Circuit, axe ou zone de feu en cours de pose : aperçu plein, et son centre ; pour une
/// mission de feu, la portée des pièces choisies (minimale et maximale), et ce qu'éclairent leurs obus éclairants.
#[allow(clippy::too_many_arguments)]
pub fn apercu_patrouille(
    p: Res<super::patrouille::Patrouillage>,
    vue: Res<VueRes>,
    terrain: Res<Terrain>,
    state: Res<crate::app::StateRes>,
    sel: Res<crate::app::SelectionRes>,
    fenetres: Query<&Window>,
    mut gizmos: Gizmos,
) {
    let (Some(v), Ok(f)) = (&vue.0, fenetres.single()) else { return };
    if !p.actif {
        return;
    }
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    if p.pose == super::patrouille::Pose::Feu {
        let pieces = super::patrouille::pieces(&state.0, &sel, p.obus);
        for x in &pieces {
            let [min, max] = x.portee;
            cercle_au_sol(&mut gizmos, v, relief, x.pos, max, CUIVRE);
            cercle_au_sol(&mut gizmos, v, relief, x.pos, min, CUIVRE.with_alpha(0.5));
        }
        if let Some((c, r)) = p.zone() {
            // À portée d'au moins une pièce : la zone en clair ; hors de portée : en cuivre.
            let a_portee = pieces.iter().any(|x| (x.portee[0]..=x.portee[1]).contains(&x.pos.distance(c)));
            let couleur = if a_portee { PAPIER } else { CUIVRE };
            cercle_au_sol(&mut gizmos, v, relief, c, f32::from(r), couleur);
            // Et ce qu'éclaireront des obus éclairants tombés au centre.
            let lumiere = pieces.iter().map(|x| x.lumiere).fold(0.0, f32::max);
            if lumiere > 0.0 {
                cercle_au_sol(&mut gizmos, v, relief, c, lumiere, couleur.with_alpha(0.5));
            }
            let centre = sol(v, relief, c);
            let k = 8.0 * v.echelle;
            gizmos.line(centre - Vec3::X * k, centre + Vec3::X * k, couleur);
            gizmos.line(centre - Vec3::Y * k, centre + Vec3::Y * k, couleur);
        }
        return;
    }
    if let Some((de, a)) = p.axe() {
        axe_de_frappe(&mut gizmos, v, relief, de, a, PAPIER, 10.0 * v.echelle);
        return;
    }
    let Some(c) = p.circuit() else { return };
    const N: usize = 160;
    let points: Vec<Vec3> = (0..=N).map(|k| sol(v, relief, c.point(k as f32 / N as f32))).collect();
    liseres::suite(&mut gizmos, v, points, PAPIER);
    let centre = sol(v, relief, c.centre);
    let r = 8.0 * v.echelle;
    gizmos.line(centre - Vec3::X * r, centre + Vec3::X * r, PAPIER);
    gizmos.line(centre - Vec3::Y * r, centre + Vec3::Y * r, PAPIER);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// De près, vers l'autre bout du monde : la ligne reste dessinée en un nombre borné de traits, et chacun la fait
    /// avancer.
    #[test]
    fn une_ligne_a_un_nombre_borne_de_traits() {
        assert_eq!(pas_de_trait(8.0, 500.0), 8.0);
        for longueur in [100_000.0f32, 9_000_000.0] {
            let pas = pas_de_trait(0.05, longueur);
            assert!(
                longueur / (2.0 * pas) <= MAX_TRAITS * 1.001 && longueur + pas > longueur,
                "{longueur} m : {pas} m"
            );
        }
    }
}
