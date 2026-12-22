//! Caisses et palettes (A-09, D-05) : ce qu'un dépôt ou une cargaison a d'emballé, le nombre de
//! colis, et ce que les ordres Emballer et Déballer peuvent y prendre. Une caisse ou une
//! palette ne porte qu'une ressource ; ce qui est sur palettes ne se distribue pas.

use beta1_common::catalogue::{Catalogue, Colis, IdRessource};
use beta1_common::protocol::{Consigne, DepotVue, EmballeVue};

/// Ce que des véhicules à fret font d'un lot d'un dépôt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Travail {
    /// Le charger, puis le porter ailleurs.
    #[default]
    Charger,
    /// Le mettre en caisses ou sur palettes.
    Emballer(Colis),
    /// Le remettre en vrac.
    Deballer,
}

impl Travail {
    /// Tous, dans l'ordre d'affichage.
    pub const TOUS: [Travail; 4] =
        [Travail::Charger, Travail::Emballer(Colis::Caisse), Travail::Emballer(Colis::Palette), Travail::Deballer];

    /// Nom dans la liste des lots.
    pub fn nom(self) -> &'static str {
        match self {
            Travail::Charger => "Charger",
            Travail::Emballer(Colis::Caisse) => "En caisses",
            Travail::Emballer(Colis::Palette) => "Sur palettes",
            Travail::Deballer => "Déballer",
        }
    }

    /// Quantité de `r` que ce travail peut prendre au dépôt `d` ; 0 : aucune.
    pub fn a_faire(self, c: &Catalogue, d: &DepotVue, r: u16) -> f32 {
        let total = quantite(d, r);
        let e = emballe(&d.emballes, r);
        let corps = c.sante().is_some_and(|s| s.corps.0 == r);
        match self {
            Travail::Charger => total,
            _ if corps => 0.0,
            Travail::Deballer => e.caisses + e.palettes,
            Travail::Emballer(genre) => {
                let (Some(x), Some(t)) = (c.emballages().map(|x| x.de(genre)), c.ressource(IdRessource(r))) else {
                    return 0.0;
                };
                if x.par_colis(t) <= 0.0 || x.contenant == Some(IdRessource(r)) {
                    return 0.0;
                }
                let fait = if genre == Colis::Caisse { e.caisses + e.palettes } else { e.palettes };
                (total - fait).max(0.0)
            }
        }
    }

    /// Consigne de ce travail sur tout un lot ; `None` pour Charger, qui attend sa destination.
    pub fn consigne(self, depot: u32, ressource: u16) -> Option<Consigne> {
        match self {
            Travail::Charger => None,
            Travail::Emballer(colis) => Some(Consigne::Emballer { depot, ressource, quantite: 0.0, colis }),
            Travail::Deballer => Some(Consigne::Deballer { depot, ressource, quantite: 0.0 }),
        }
    }

    /// Contenants vides qu'a le dépôt `d` pour ce travail ; `None` : il n'en demande pas.
    pub fn vides(self, c: &Catalogue, d: &DepotVue) -> Option<f32> {
        let Travail::Emballer(genre) = self else { return None };
        c.emballages()?.de(genre).contenant.map(|v| quantite(d, v.0))
    }
}

/// Quantité de `r` d'un dépôt, emballée ou non.
fn quantite(d: &DepotVue, r: u16) -> f32 {
    d.stocks.iter().find(|x| x.0 == r).map_or(0.0, |x| x.1)
}

/// Part emballée de `r`.
fn emballe(emballes: &[EmballeVue], r: u16) -> EmballeVue {
    let rien = EmballeVue { ressource: r, caisses: 0.0, palettes: 0.0 };
    emballes.iter().find(|e| e.ressource == r).copied().unwrap_or(rien)
}

/// Quantité de `r` qu'un dépôt distribue sans déballer ; `None` : il n'en a pas la ligne.
pub fn disponible(d: &DepotVue, r: u16) -> Option<f32> {
    let total = d.stocks.iter().find(|x| x.0 == r)?.1;
    Some((total - emballe(&d.emballes, r).palettes).max(0.0))
}

/// Colis de `r` en mots, après son nom : « · 2 palettes, 15 caisses » ; vide : tout est en vrac.
pub fn colis(c: Option<&Catalogue>, emballes: &[EmballeVue], r: u16) -> String {
    let e = emballe(emballes, r);
    let compte = |genre: Colis, q: f32| {
        let n = c.and_then(|c| Some(c.emballages()?.de(genre).colis(c.ressource(IdRessource(r))?, q))).unwrap_or(0);
        let nom = if genre == Colis::Caisse { "caisse" } else { "palette" };
        let nombre = crate::nombres::milliers(u64::from(n));
        (n > 0).then(|| format!("{nombre} {nom}{}", if n > 1 { "s" } else { "" }))
    };
    let mots: Vec<String> =
        [compte(Colis::Palette, e.palettes), compte(Colis::Caisse, e.caisses)].into_iter().flatten().collect();
    if mots.is_empty() { String::new() } else { format!(" · {}", mots.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::catalogue::{Contenu, Emballages, TypeEmballage, TypeRessource, UniteCompte};
    use beta1_common::geo::Pos;

    #[test]
    fn ce_qui_s_emballe_et_se_deballe() {
        let r = |id: &str, masse| TypeRessource { id: id.into(), unite: UniteCompte::Piece, masse, volume: 1.0 };
        let caisse = TypeEmballage { masse: 40.0, volume: 60.0, contenant: None, rapidite: 2.0, debit: 10.0 };
        let palette = TypeEmballage { masse: 1000.0, volume: 1500.0, contenant: Some(IdRessource(1)), ..caisse };
        // Un mur trop lourd pour tout colis, des palettes vides, des rations.
        let c = Catalogue::new(Contenu {
            ressources: vec![r("mur", 3500.0), r("palettes", 25.0), r("rations", 2.0)],
            emballages: Some(Emballages { caisse, palette }),
            ..Default::default()
        })
        .unwrap();
        let d = DepotVue {
            numero: 0,
            pos: Pos::new(100, 6800, 0.0, 0.0),
            rayon: 50.0,
            stocks: vec![(0, 4.0), (1, 12.0), (2, 2000.0)],
            emballes: vec![EmballeVue { ressource: 2, caisses: 30.0, palettes: 1200.0 }],
            mairie: false,
            navire: None,
        };
        let faire = |r| Travail::TOUS.map(|t| t.a_faire(&c, &d, r));
        assert_eq!(faire(2), [2000.0, 770.0, 800.0, 1230.0]);
        assert_eq!(faire(0), [4.0, 0.0, 0.0, 0.0], "trop lourd : en vrac seulement");
        assert_eq!(faire(1), [12.0, 12.0, 0.0, 0.0], "une palette ne se met pas sur palette");
        assert_eq!(Travail::Emballer(Colis::Palette).vides(&c, &d), Some(12.0));
        assert_eq!(Travail::Emballer(Colis::Caisse).vides(&c, &d), None);
        assert_eq!((disponible(&d, 2), disponible(&d, 0), disponible(&d, 9)), (Some(800.0), Some(4.0), None));
        // 500 rations par palette, 20 par caisse ; les colis entamés comptent.
        assert_eq!(colis(Some(&c), &d.emballes, 2), " · 3 palettes, 2 caisses");
        assert_eq!(colis(Some(&c), &d.emballes, 0), "");
    }
}
