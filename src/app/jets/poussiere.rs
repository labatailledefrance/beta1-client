//! La poussière d'un bâtiment qui s'effondre (B-02) : des nuages qui jaillissent de ses murs, roulent autour de ses gravats et
//! retombent.

use super::*;
use crate::state::TempsDuJeu;
use crate::terrain::Effondrement;

/// Effondrements dans la poussière à la fois, les plus proches : un souffle nucléaire en abat des centaines d'un coup.
const AU_PLUS: usize = 32;
/// Rien au-delà de cette distance du point visé (m).
const PORTEE: f32 = 2500.0;
/// Nuages d'un effondrement, le premier au milieu, et leur vie, du plus bref au plus long (s).
const NUAGES: u32 = 7;
const VIE: [f32; 2] = [6.0, 10.0];

/// Effondrements dont la poussière n'est pas retombée, et quand ils ont commencé (s de jeu).
#[derive(Resource, Default)]
pub(super) struct Poussieres(Vec<(Effondrement, f32)>);

impl Poussieres {
    /// Oublie ce qui est retombé à l'instant `jeu` (s), et prend les effondrements `neufs` autour de `centre`.
    fn suivre<'a>(&mut self, neufs: impl Iterator<Item = &'a Effondrement>, centre: Pos, jeu: f32) {
        self.0.retain(|(_, t)| (0.0..VIE[1]).contains(&(jeu - t)));
        let loin = |e: &Effondrement| e.centre.distance(centre);
        self.0.extend(neufs.filter(|e| loin(e) < PORTEE).map(|e| (*e, jeu)));
        if self.0.len() > AU_PLUS {
            self.0.sort_by(|a, b| loin(&a.0).total_cmp(&loin(&b.0)));
            self.0.truncate(AU_PLUS);
        }
    }
}

/// Nuages de l'effondrement `e`, de pied `pied` dans le repère du rendu, `depuis` secondes après son début.
fn nuages(e: &Effondrement, pied: Vec3, depuis: f32) -> impl Iterator<Item = Forme> {
    let (rayon, hauteur) = (e.rayon, e.hauteur);
    let graine = (e.centre.local[0] + 3.0 * e.centre.local[1]).rem_euclid(61.0);
    (0..NUAGES).filter_map(move |k| {
        let part = k as f32 / (NUAGES - 1) as f32;
        let age = depuis / (VIE[0] + (VIE[1] - VIE[0]) * part);
        // Il jaillit, puis se traîne.
        let elan = age.sqrt();
        let demi = (0.45 * rayon + 0.3 * hauteur) * (0.55 + 0.85 * elan) * Vec2::new(1.15, 0.8);
        let sens = Vec2::from_angle(graine + k as f32 * std::f32::consts::TAU / (NUAGES - 1) as f32);
        let ecart = if k == 0 { 0.0 } else { rayon * (0.35 + 0.8 * elan) };
        let centre = pied + (sens * ecart).extend(0.5 * demi.y + 0.25 * hauteur * elan);
        (age < 1.0).then_some(Forme::Nuage { centre, demi, age, graine: graine + 7.3 * k as f32 })
    })
}

/// Ajoute aux jets de l'image la poussière des effondrements en cours, sur le relief seulement.
pub(super) fn lever(
    (jeu, vue, globe, terrain): (Res<TempsDuJeu>, Res<VueRes>, Res<GlobeRes>, Res<Terrain>),
    fenetres: Query<&Window>,
    mut neufs: MessageReader<Effondrement>,
    mut poussieres: ResMut<Poussieres>,
    mut jets: ResMut<Jets>,
) {
    let Some(v) = &vue.0 else { return neufs.clear() };
    if neufs.is_empty() && poussieres.0.is_empty() {
        return;
    }
    poussieres.suivre(neufs.read(), v.centre, jeu.0);
    let pres = v.distance(fenetres.single().map_or(720.0, |f| f.height())) <= crate::relief::VISIBLE;
    if globe.actif() || !pres {
        return;
    }
    for (e, t) in &poussieres.0 {
        let formes = nuages(e, sol(v, Some(&terrain), e.centre), jeu.0 - t);
        jets.pieces.extend(formes.map(|forme| Piece { matiere: Matiere::Poussiere, forme }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::BREST;

    fn effondrement(x: f32) -> Effondrement {
        Effondrement { centre: BREST.offset([x, 0.0]).normalized(), rayon: 10.0, hauteur: 12.0 }
    }

    #[test]
    fn la_poussiere_roule_puis_retombe() {
        let e = effondrement(0.0);
        let a = |t| nuages(&e, Vec3::ZERO, t).collect::<Vec<_>>();
        assert_eq!((a(0.0).len(), a(VIE[1]).len()), (NUAGES as usize, 0));
        assert!(!a(0.5 * (VIE[0] + VIE[1])).is_empty(), "les derniers se traînent");
        // Aussi loin de lui qu'ils sont larges : aucun ne flotte, tous grossissent.
        let etendue = |t| {
            let bords = a(t).into_iter().map(|f| match f {
                Forme::Nuage { centre, demi, .. } => {
                    assert!(centre.z - demi.y < 0.0 || centre.z < e.hauteur, "{centre} {demi}");
                    centre.truncate().length() + demi.x
                }
                _ => panic!(),
            });
            bords.fold(0.0f32, f32::max)
        };
        assert!(etendue(0.1) < etendue(3.0) && etendue(3.0) < 5.0 * e.rayon);
    }

    #[test]
    fn les_plus_proches_seuls() {
        let mut p = Poussieres::default();
        let tous: Vec<Effondrement> = (0..60).map(|k| effondrement(60.0 * k as f32)).collect();
        p.suivre(tous.iter().rev(), BREST, 1.0);
        assert_eq!(p.0.len(), AU_PLUS);
        assert!(p.0.iter().all(|(e, _)| e.centre.distance(BREST) < 60.0 * AU_PLUS as f32));
        p.suivre([].iter(), BREST, 1.0 + VIE[1]);
        assert!(p.0.is_empty());
    }
}
