//! Un bâtiment vu de près (B-02, E-01) : son étude, dessinée par le modèle de sa famille en pièces
//! pleines et ajourées.

use super::etude::Etude;
use super::famille::Famille;
use super::trousse::Trousse;
use super::vocation::Vocation;
use super::{BRULE, edifices, habitat, lieux, natures, usages};
use crate::relief::Maillage;

/// Part de la lumière que rend une façade noircie par le feu.
const SUIE: f32 = 0.42;

/// Maillages d'un bâtiment de près : pièces pleines, puis ajourées (deux faces, découpées).
#[derive(Debug, Default)]
pub struct Detail {
    /// Pièces pleines.
    pub plein: Maillage,
    /// Ferronneries, feuillages, inscriptions.
    pub ajoure: Maillage,
}

impl Detail {
    /// Triangles.
    pub fn triangles(&self) -> usize {
        (self.plein.indices.len() + self.ajoure.indices.len()) / 3
    }
}

/// L'état d'un bâtiment (`batiments::batiment`) se montre de près : debout, vitres soufflées ou
/// non, noirci ou non. Éventré ou effondré, il n'a plus que sa ruine.
pub fn montrable(etat: u8) -> bool {
    etat & 3 < 2
}

/// Dessine un bâtiment étudié, dans l'état `etat`.
pub fn detailler(etudes: &[Etude<'_>], etat: u8) -> Detail {
    let brule = etat & BRULE != 0;
    let mut out = Detail::default();
    for e in etudes {
        let mut m = Trousse::new(e.b.graine);
        m.soufflees = brule || etat & 3 != 0;
        dessiner(&mut m, e);
        m.finir(e.b.origine, e.b.ang);
        if brule {
            for c in m.plein.couleurs.iter_mut().chain(&mut m.ajoure.couleurs) {
                *c = [c[0] * SUIE, c[1] * SUIE, c[2] * SUIE, c[3]];
            }
        }
        out.plein.joindre(m.plein);
        out.ajoure.joindre(m.ajoure);
    }
    out
}

/// Le modèle de la famille.
fn dessiner(m: &mut Trousse, e: &Etude<'_>) {
    let q = &e.projet();
    match e.f {
        Famille::Habitat(k) => habitat::dessiner(m, q, k),
        Famille::Commerce => usages::commerce(m, q),
        Famille::Industriel => usages::industriel(m, q),
        Famille::Agricole => usages::agricole(m, q),
        Famille::Sportif => usages::sportif(m, q),
        Famille::Annexe => usages::annexe(m, q),
        Famille::Legere => usages::legere(m, q),
        Famille::Serre => usages::serre(m, q),
        Famille::Silo => usages::silo(m, q),
        Famille::Tribune => usages::tribune(m, q),
        Famille::Mairie => {
            usages::mairie(m, q);
            lieux::dessus(m, q, Vocation::Mairie);
        }
        Famille::Lieu(v) => lieux::dessiner(m, q, v),
        Famille::Eglise => natures::eglise(m, q, e.clocher.as_ref()),
        Famille::Chapelle => natures::chapelle(m, q),
        Famille::Monument => natures::monument(m, q),
        Famille::Chateau => natures::chateau(m, q),
        Famille::Tour => natures::tour(m, q),
        Famille::Moulin => natures::moulin(m, q),
        Famille::Fort => natures::fort(m, q),
        Famille::Arc => edifices::arc(m, q),
        Famille::Arene => edifices::arene(m, q),
        Famille::Phare => edifices::phare(m, q),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batiments::Repli;
    use crate::batiments::corps::tests::{sol_plat, style};
    use crate::batiments::etude::Lieu;
    use crate::batiments::tests::{bat, rect};
    use beta1_common::affichage::{HABITATS, Style};
    use beta1_common::tile::codes::{BUILDING_NATURES, USAGES};
    use beta1_common::tile::sections::Building;

    fn detail(b: &Building, st: &Style, etat: u8) -> Detail {
        detail_de(b, st, etat, None)
    }

    fn detail_de(b: &Building, st: &Style, etat: u8, vocation: Option<Vocation>) -> Detail {
        let (sol, repli) = (sol_plat(), Repli::new(std::slice::from_ref(b)));
        let lieu = Lieu { repli: &repli, sol: &sol, style: st };
        detailler(&lieu.etudier(b, &[], vocation), etat)
    }

    /// Ce qui cloche dans un maillage : vide, trop lourd, tableaux de longueurs différentes, valeurs
    /// infinies, normales non unitaires, couche inconnue ou du mauvais maillage, sommets loin de
    /// l'emprise, triangles tournés à l'envers de leur normale.
    fn defauts(d: &Detail, portee: f32) -> Vec<String> {
        let mut v = Vec::new();
        if d.plein.indices.is_empty() || d.triangles() > 160_000 {
            v.push(format!("{} triangles", d.triangles()));
        }
        for (m, ajoure) in [(&d.plein, false), (&d.ajoure, true)] {
            let n = m.positions.len();
            if [m.normales.len(), m.couleurs.len(), m.uv.len(), m.uv_b.len()] != [n; 4]
                || m.indices.iter().any(|i| *i as usize >= n)
            {
                v.push(format!("tableaux de longueurs différentes, {n} sommets"));
                continue;
            }
            let fautif = (0..n).find(|&k| {
                let (p, nor, uv, b) = (m.positions[k], m.normales[k], m.uv[k], m.uv_b[k]);
                let couche = b[0] as u32 % 64;
                let fini = (p[0] + p[1] + p[2] + uv[0] + uv[1] + b[0] + b[1]).is_finite();
                let unitaire = (nor[0] * nor[0] + nor[1] * nor[1] + nor[2] * nor[2] - 1.0).abs() < 2e-2;
                let place = p[0].abs() < portee && p[1].abs() < portee;
                !(fini && unitaire && place && couche < 43 && (couche >= 32) == ajoure)
            });
            if let Some(k) = fautif {
                v.push(format!("sommet {:?}, normale {:?}, {:?}", m.positions[k], m.normales[k], m.uv_b[k]));
            }
            let a_l_envers = |t: &&[u32; 3]| {
                let [a, b, c] = t.map(|i| m.positions[i as usize]);
                let n = m.normales[t[0] as usize];
                let (e, f) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let x = [e[1] * f[2] - e[2] * f[1], e[2] * f[0] - e[0] * f[2], e[0] * f[1] - e[1] * f[0]];
                x[0] * n[0] + x[1] * n[1] + x[2] * n[2] < -1e-4
            };
            let envers: Vec<_> = m.indices.as_chunks::<3>().0.iter().filter(a_l_envers).collect();
            if let Some(t) = envers.first() {
                v.push(format!("{} triangles à l'envers, dont {:?}", envers.len(), m.positions[t[0] as usize]));
            }
        }
        v
    }

    /// Échoue sur toutes les fautes à la fois, quarante au plus.
    fn aucune(fautes: &[String]) {
        assert!(fautes.is_empty(), "{} fautes\n{}", fautes.len(), fautes[..fautes.len().min(40)].join("\n"));
    }

    #[test]
    fn toutes_les_familles_se_dessinent() {
        let st = style();
        let formes = [
            rect(0.0, 0.0, 12.0, 9.0),
            rect(0.0, 0.0, 5.0, 11.0),
            rect(0.0, 0.0, 42.0, 24.0),
            vec![[0.0, 0.0], [22.0, 0.0], [22.0, 9.0], [10.0, 9.0], [10.0, 21.0], [0.0, 21.0]],
            (0..18).map(|k| (k as f32 * 20.0).to_radians().sin_cos()).map(|(s, c)| [6.0 * c, 5.0 * s]).collect(),
            vec![[0.0, 0.0], [14.0, 2.0], [17.0, 9.0], [6.0, 13.0], [2.0, 7.0]],
        ];
        let mut fautes = Vec::new();
        let mut voir = |b: &Building, etat, nom: String| {
            fautes.extend(defauts(&detail(b, &st, etat), 90.0).into_iter().map(|f| format!("{nom} : {f}")));
        };
        for (k, f) in formes.iter().enumerate() {
            for h in [25, 62, 130, 260] {
                for n in 0..BUILDING_NATURES.len() as u8 {
                    let mut b = bat(u64::from(n) + 31 * k as u64, f.clone());
                    (b.nature, b.height_dm, b.door) = (n, Some(h), Some((0, 40)));
                    voir(&b, 0, format!("nature {n}, forme {k}, {h} dm"));
                }
                for u in 0..USAGES.len() as u8 {
                    for (toit, dur) in [(None, (4, 1)), (Some(0), (3, 4)), (Some(32), (1, 2))] {
                        let mut b = bat(u64::from(u) + 7 * k as u64, f.clone());
                        (b.usage1, b.height_dm, b.roof_dm, b.materials) = (u, Some(h), toit, Some(dur));
                        voir(&b, 1, format!("usage {u}, forme {k}, {h} dm, toit {toit:?}"));
                    }
                }
            }
        }
        for (k, f) in formes.iter().enumerate() {
            for h in [45, 104, 160] {
                let mut b = bat(k as u64, f.clone());
                (b.height_dm, b.door) = (Some(h), Some((0, 40)));
                let d = detail_de(&b, &st, 0, Some(Vocation::Mairie));
                fautes.extend(defauts(&d, 90.0).into_iter().map(|x| format!("mairie, forme {k}, {h} dm : {x}")));
            }
        }
        aucune(&fautes);
    }

    /// Un lieu à occuper tient sur toute emprise, du transformateur à la halle de 120 m, cour comprise.
    #[test]
    fn tous_les_lieux_se_dessinent() {
        let st = style();
        let mut avec_cour = bat(6, rect(-20.0, -20.0, 40.0, 40.0));
        avec_cour.polygons[0].push(rect(-10.0, -10.0, 20.0, 20.0).into_iter().rev().collect());
        let formes = [
            rect(0.0, 0.0, 12.0, 9.0),
            rect(0.0, 0.0, 4.0, 5.5),
            rect(-60.0, -15.0, 120.0, 30.0),
            vec![[0.0, 0.0], [22.0, 0.0], [22.0, 9.0], [10.0, 9.0], [10.0, 21.0], [0.0, 21.0]],
            vec![[0.0, 0.0], [14.0, 2.0], [17.0, 9.0], [6.0, 13.0], [2.0, 7.0]],
            vec![[0.0, 0.0], [30.0, 0.0], [0.0, 3.0]],
        ];
        let bats = formes.into_iter().zip(10..).map(|(f, id)| bat(id, f)).chain([avec_cour]);
        let mut fautes = Vec::new();
        for (k, mut b) in bats.enumerate() {
            for (h, toit, etat) in [(24, None, 0), (62, Some(0), 1), (130, Some(32), 1 | BRULE), (260, None, 0)] {
                (b.height_dm, b.roof_dm, b.door) = (Some(h), toit, (k % 2 == 0).then_some((0, 40)));
                for v in Vocation::TOUTES {
                    let d = detail_de(&b, &st, etat, Some(v));
                    fautes.extend(defauts(&d, 90.0).into_iter().map(|f| format!("{v:?}, forme {k}, {h} dm : {f}")));
                }
            }
        }
        aucune(&fautes);
    }

    #[test]
    fn tous_les_habitats_se_dessinent() {
        // De la remise au grand immeuble ; un seul grand immeuble, ils se ressemblent.
        let tailles =
            [(5.0, 12.0, 60, 4), (11.0, 9.0, 58, 4), (16.0, 12.0, 190, 2), (3.2, 3.2, 40, 2), (42.0, 13.0, 220, 1)];
        let mut fautes = Vec::new();
        for (k, nom) in HABITATS.iter().enumerate() {
            let mut st = style();
            let k = k as u8;
            let h = &mut st.habitat;
            (h.ancienne, h.recente, h.ville, h.immeuble, h.ensemble) = (k, k, k, k, k);
            for (l, w, h, exemplaires) in tailles {
                for id in 0..exemplaires {
                    let mut b = bat(id, rect(0.0, 0.0, l, w));
                    (b.height_dm, b.door, b.usage2) = (Some(h), Some((0, 100)), if id % 2 == 0 { 3 } else { 254 });
                    for etat in [0, 1 | BRULE] {
                        let d = detail(&b, &st, etat);
                        let ici = format!("{nom} {l} × {w}, {h} dm, n° {id}, état {etat}");
                        fautes.extend(defauts(&d, 120.0).into_iter().map(|f| format!("{ici} : {f}")));
                        if id == 1 && d.plein.positions != detail(&b, &st, etat).plein.positions {
                            fautes.push(format!("{ici} : pas toujours la même forme"));
                        }
                    }
                }
            }
        }
        aucune(&fautes);
    }

    #[test]
    fn noirci_par_le_feu() {
        let (b, st) = (bat(5, rect(0.0, 0.0, 12.0, 9.0)), style());
        let clair = |d: &Detail| {
            d.plein.couleurs.iter().map(|c| c[0] + c[1] + c[2]).sum::<f32>() / d.plein.couleurs.len() as f32
        };
        assert!(clair(&detail(&b, &st, BRULE)) < 0.6 * clair(&detail(&b, &st, 0)));
        assert!(montrable(0) && montrable(1 | BRULE) && !montrable(2) && !montrable(3 | BRULE));
    }
}
