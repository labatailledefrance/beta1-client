//! Étude d'un bâtiment (B-02) : de ce qu'en dit la tile à ce qui se dessine, corps, famille, toit et
//! teintes. La même étude sert de près ([`super::detail`]) et de loin ([`super::masse`]) : un
//! bâtiment ne change ni de toit ni de couleur quand on s'en approche.

use beta1_common::affichage::Style;
use beta1_common::batiment::point_de_porte;
use beta1_common::tile::sections::Building;

use super::corps::{Corps, Releve, Voisin, distance};
use super::famille::{Famille, Projet, Teintes, toiture};
use super::natures::Clocher;
use super::toits::Toiture;
use super::trousse::{P2, aire, aretes};
use super::vocation::Vocation;
use super::{COMMERCE, Repli, SOCLE_MAX, TOIT_PLAT, hacher, materiaux_connus};
use crate::relief::Sol;

/// Ce qu'il faut savoir de la tile pour étudier ses bâtiments.
#[derive(Clone, Copy)]
pub struct Lieu<'a> {
    /// Hauteurs et matériaux de repli.
    pub repli: &'a Repli,
    /// Relief.
    pub sol: &'a Sol,
    /// Style régional.
    pub style: &'a Style,
}

/// Une emprise d'un bâtiment, prête à dessiner.
pub struct Etude<'a> {
    /// Corps.
    pub b: Corps<'a>,
    /// Famille.
    pub f: Famille,
    /// Toit.
    pub t: Toiture,
    /// Teintes.
    pub p: Teintes,
    /// Commerce au rez-de-chaussée d'un immeuble.
    pub boutique: bool,
    /// Clocher d'une église.
    pub clocher: Option<Clocher>,
}

impl Etude<'_> {
    /// Ce qu'en lisent les modèles des familles.
    pub fn projet(&self) -> Projet<'_> {
        Projet { b: &self.b, t: &self.t, p: self.p, boutique: self.boutique }
    }
}

/// Altitudes du sol sous une emprise : la plus basse, et celle du rez-de-chaussée, au plus
/// [`SOCLE_MAX`] au-dessus (au-delà, le bâtiment s'enfonce dans la pente).
pub fn assise(sol: &Sol, contour: &[P2]) -> P2 {
    let (bas, haut) =
        contour.iter().map(|p| sol.altitude(*p)).fold((f32::MAX, f32::MIN), |(bas, haut), z| (bas.min(z), haut.max(z)));
    [bas, bas + (haut - bas).min(SOCLE_MAX)]
}

/// Second matériau des murs d'un code des fichiers fonciers (façade en pierre, cour en brique) ;
/// 0 s'il n'y en a pas.
fn second(code: u8) -> u8 {
    if code >= 10 && (1..=6).contains(&(code % 10)) { code % 10 } else { 0 }
}

impl<'a> Lieu<'a> {
    /// Emprises de bâtiments, telles que les voient leurs voisins.
    pub fn voisins<'b>(&self, bats: impl Iterator<Item = &'b Building>) -> Vec<Voisin> {
        bats.flat_map(|b| {
            let h = self.repli.hauteur(b);
            b.polygons.iter().filter_map(|p| p.first()).map(move |r| (r, h))
        })
        .map(|(r, h)| Voisin { p: r.clone(), z: assise(self.sol, r)[0] + h })
        .collect()
    }

    /// Étudie chaque emprise d'un bâtiment, entouré de `voisins` ; `vocation` : le lieu à occuper qu'il sert, montré sur
    /// sa plus grande emprise.
    pub fn etudier(&self, b: &Building, voisins: &[Voisin], vocation: Option<Vocation>) -> Vec<Etude<'a>> {
        let taille = |a: &[Vec<P2>]| a.first().map_or(0.0, |r| aire(r).abs());
        let grande = b.polygons.iter().map(|a| taille(a)).fold(0.0, f32::max);
        let graine = hacher(b.id);
        let materiaux = self.repli.materiaux(b, graine);
        let bas = b.roof_dm.is_some_and(|h| (h as f32) / 10.0 < TOIT_PLAT);
        let h = self.repli.hauteur(b);
        let porte = point_de_porte(b);
        let une = |anneaux: &Vec<Vec<P2>>| {
            let sols = assise(self.sol, anneaux.first()?);
            // La porte n'est que sur une des emprises.
            let porte = porte.filter(|q| aretes(&anneaux[0]).any(|(a, c)| distance(*q, a, c) < 0.1));
            let r = Releve {
                anneaux,
                porte,
                h: (sols[0] + h - sols[1]).max(2.2),
                dz: b.roof_dm.map(|d| d as f32 / 10.0).filter(|d| *d >= TOIT_PLAT),
                niveaux: b.floors.filter(|n| *n > 0),
                materiaux,
                second: b.materials.map_or(0, |m| second(m.0)),
                sols,
                graine,
            };
            let mut c = Corps::new(&r, voisins, self.sol, self.style)?;
            let famille = |v| Famille::new(b, &c, bas || materiaux.1 == 4, v);
            let principale = taille(anneaux) >= grande;
            let f = match famille(vocation.filter(|v| *v == Vocation::Mairie || principale)) {
                // Un seul beffroi par mairie.
                Famille::Lieu(_) if !principale => famille(None),
                f => f,
            };
            // Un hangar ou une usine aux matériaux inconnus n'est pas de la pierre des maisons de la tile.
            if f.activite() {
                let (murs, toit) = materiaux_connus(b);
                c.materiaux = (murs.unwrap_or(0), toit.unwrap_or(0));
            }
            // Un atelier d'armement est de brique, sous des sheds.
            if f == Famille::Lieu(Vocation::Armement) {
                c.materiaux = (4, 1);
            }
            let plat = bas || c.materiaux.1 == 4;
            let t = toiture(f, &c, plat);
            let p = Teintes::new(f, &c);
            let boutique = matches!(f, Famille::Habitat(_)) && (b.usage1 == COMMERCE || b.usage2 == COMMERCE);
            let clocher = if f == Famille::Eglise { Clocher::new(&c, &t) } else { None };
            Some(Etude { b: c, f, t, p, boutique, clocher })
        };
        b.polygons.iter().filter_map(une).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batiments::corps::tests::{sol_plat, style};
    use crate::batiments::tests::{bat, rect};
    use crate::batiments::{AGRICOLE, INDUSTRIEL};

    #[test]
    fn porte_voisin_et_second_materiau() {
        let (sol, st) = (sol_plat(), style());
        let mut b = bat(1, rect(0.0, 0.0, 6.0, 9.0));
        b.door = Some((0, 40));
        b.materials = Some((14, 2));
        let v = bat(2, rect(6.0, 0.0, 6.0, 9.0));
        let bats = [b, v];
        let repli = Repli::new(&bats);
        let lieu = Lieu { repli: &repli, sol: &sol, style: &st };
        let e = lieu.etudier(&bats[0], &lieu.voisins(bats[1..].iter()), None);
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].b.materiaux.0, e[0].b.second), (1, 4));
        assert!(e[0].b.porte.is_some());
        assert_eq!(e[0].b.cotes().iter().filter(|c| !c.libre()).count(), 1, "un mitoyen, à droite");
        assert_eq!((second(4), second(19), second(41)), (0, 0, 1));
    }

    #[test]
    fn activites_sans_la_pierre_des_voisins() {
        // Une maison de pierre à ardoises, une remise, et trois bâtiments aux matériaux inconnus.
        let (sol, st) = (sol_plat(), style());
        let mut maison = bat(1, rect(0.0, 0.0, 9.0, 9.0));
        maison.materials = Some((10, 20));
        let mut bats = vec![maison];
        for (usage, leger, l) in
            [(0, false, 9.0), (INDUSTRIEL, false, 40.0), (AGRICOLE, true, 22.0), (AGRICOLE, true, 8.0)]
        {
            let mut b = bat(bats.len() as u64 + 1, rect(60.0 * bats.len() as f32, 0.0, l, l.min(16.0)));
            (b.usage1, b.light, b.height_dm, b.materials) = (usage, leger, Some(60), None);
            bats.push(b);
        }
        let repli = Repli::new(&bats);
        let lieu = Lieu { repli: &repli, sol: &sol, style: &st };
        let vu: Vec<_> =
            bats.iter().map(|b| lieu.etudier(b, &[], None).remove(0)).map(|e| (e.f, e.b.materiaux)).collect();
        let habitat = vu[0].0;
        assert!(matches!(habitat, Famille::Habitat(_)));
        assert_eq!(vu[1], (habitat, (1, 2)), "une maison prend les matériaux de la tile");
        assert_eq!(vu[2], (Famille::Industriel, (0, 0)));
        assert_eq!(vu[3], (Famille::Agricole, (0, 0)), "une étable, même de construction légère");
        assert_eq!(vu[4], (Famille::Legere, (0, 0)), "un abri de ferme");
    }
}
