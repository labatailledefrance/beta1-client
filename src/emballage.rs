//! Caisses, palettes et conteneurs (A-09, D-05) : ce qu'un dépôt ou une cargaison a d'emballé, le
//! nombre de colis, et ce que les ordres Emballer et Déballer peuvent y prendre. Une caisse ou une
//! palette ne porte qu'une ressource ; ce qui est sur palettes ne se distribue pas. Un conteneur
//! mélange des palettes, à part des stocks.

use std::collections::BTreeSet;

use beta1_common::catalogue::{Catalogue, Colis, IdRessource};
use beta1_common::protocol::{Consigne, ConteneurVue, DepotVue, EmballeVue};

use crate::textes::Textes;

/// Conteneurs dont on montre le contenu, au plus ; les suivants sont seulement comptés.
const MAX_CONTENEURS: usize = 4;

/// Ce que des véhicules à fret font d'un lot d'un dépôt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Travail {
    /// Le charger, puis le porter ailleurs.
    #[default]
    Charger,
    /// Le mettre en caisses, sur palettes, ou ses palettes en conteneurs.
    Emballer(Colis),
    /// Le remettre en vrac ; ouvrir les conteneurs.
    Deballer,
}

impl Travail {
    /// Tous, dans l'ordre d'affichage.
    pub const TOUS: [Travail; 5] = [
        Travail::Charger,
        Travail::Emballer(Colis::Caisse),
        Travail::Emballer(Colis::Palette),
        Travail::Emballer(Colis::Conteneur),
        Travail::Deballer,
    ];

    /// Nom dans la liste des lots.
    pub fn nom(self) -> &'static str {
        match self {
            Travail::Charger => "Charger",
            Travail::Emballer(Colis::Caisse) => "En caisses",
            Travail::Emballer(Colis::Palette) => "Sur palettes",
            Travail::Emballer(Colis::Conteneur) => "En conteneurs",
            Travail::Deballer => "Déballer",
        }
    }

    /// Lots que ce travail peut prendre au dépôt `d` : (ressource, quantité), ressources
    /// croissantes ; `leve` : un des véhicules choisis porte des conteneurs ([`leve`]).
    pub fn lots(self, c: &Catalogue, d: &DepotVue, leve: bool) -> Vec<(u16, f32)> {
        let mut ressources: BTreeSet<u16> = d.stocks.iter().map(|x| x.0).collect();
        ressources.extend(d.conteneurs.iter().flat_map(|k| &k.contenu).map(|x| x.0));
        ressources.extend(c.emballages().and_then(|x| x.conteneur).map(|x| x.vide.0));
        ressources.into_iter().map(|r| (r, self.a_faire(c, d, r, leve))).filter(|x| x.1 > 0.0).collect()
    }

    /// Quantité de `r` que ce travail peut prendre au dépôt `d` ; 0 : aucune.
    fn a_faire(self, c: &Catalogue, d: &DepotVue, r: u16, leve: bool) -> f32 {
        let total = quantite(d, r);
        let e = emballe(&d.emballes, r);
        let corps = c.sante().is_some_and(|s| s.corps.0 == r);
        let conteneur = c.emballages().and_then(|x| x.conteneur);
        match self {
            Travail::Charger if leve => total + en_conteneurs(&d.conteneurs, r).1,
            Travail::Charger => total,
            _ if corps => 0.0,
            // Déballer la ressource des conteneurs vides, c'est ouvrir les pleins.
            Travail::Deballer if conteneur.is_some_and(|x| x.vide.0 == r) => d.conteneurs.len() as f32,
            Travail::Deballer => e.caisses + e.palettes,
            Travail::Emballer(Colis::Conteneur) if conteneur.is_some() => e.palettes,
            Travail::Emballer(genre) => {
                let x = c.emballages().and_then(|x| x.de(genre));
                let (Some(x), Some(t)) = (x, c.ressource(IdRessource(r))) else { return 0.0 };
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

    /// Contenants vides qu'a le dépôt `d` pour ce travail, en mots : « 12 palettes vides » ;
    /// `None` : il n'en demande pas.
    pub fn vides(self, c: &Catalogue, d: &DepotVue) -> Option<String> {
        let Travail::Emballer(genre) = self else { return None };
        let n = quantite(d, c.emballages()?.vide(genre)?.0).floor();
        let nom = if genre == Colis::Conteneur { "conteneur" } else { "palette" };
        let s = if n >= 2.0 { "s" } else { "" };
        Some(format!("{} {nom}{s} vide{s}", crate::nombres::arrondi(n)))
    }
}

/// Un véhicule de ce genre porte-t-il des conteneurs pleins ?
pub fn leve(c: &Catalogue, genre: u16) -> bool {
    let vehicule = c.unites().get(usize::from(genre)).and_then(|t| t.vehicule.as_ref());
    vehicule.and_then(|v| v.fret).is_some_and(|f| f.levage > 0.0)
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

/// Conteneurs qui contiennent de la ressource `r`, et combien.
fn en_conteneurs(conteneurs: &[ConteneurVue], r: u16) -> (usize, f32) {
    let parts = conteneurs.iter().flat_map(|k| &k.contenu).filter(|x| x.0 == r && x.1 > 0.0);
    parts.fold((0, 0.0), |(n, total), x| (n + 1, total + x.1))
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
        let n = c.and_then(|c| Some(c.emballages()?.de(genre)?.colis(c.ressource(IdRessource(r))?, q))).unwrap_or(0);
        let nom = if genre == Colis::Caisse { "caisse" } else { "palette" };
        let nombre = crate::nombres::milliers(u64::from(n));
        (n > 0).then(|| format!("{nombre} {nom}{}", if n > 1 { "s" } else { "" }))
    };
    let mots: Vec<String> =
        [compte(Colis::Palette, e.palettes), compte(Colis::Caisse, e.caisses)].into_iter().flatten().collect();
    if mots.is_empty() { String::new() } else { format!(" · {}", mots.join(", ")) }
}

/// Un lot en mots : (nom et colis, quantité).
pub fn lot(c: Option<&Catalogue>, textes: &Textes, emballes: &[EmballeVue], (r, q): (u16, f32)) -> (String, String) {
    let id = IdRessource(r);
    let nom = c.map_or_else(|| format!("ressource {r}"), |c| textes.nom_ressource(c, id));
    let unite = c.and_then(|c| c.ressource(id)).map(|t| t.unite);
    (nom + &colis(c, emballes, r), crate::nombres::quantite(q, unite))
}

/// Où est le reste de `r`, après ses colis : « · dans 2 conteneurs » ; vide : aucun n'en a.
pub fn dans_conteneurs(conteneurs: &[ConteneurVue], r: u16) -> String {
    match en_conteneurs(conteneurs, r).0 {
        0 => String::new(),
        1 => " · dans 1 conteneur".to_owned(),
        n => format!(" · dans {n} conteneurs"),
    }
}

/// Conteneurs pleins en mots, (nom, quantité) : chacun, la masse de ce qu'il porte, puis ses
/// palettes ; au-delà de [`MAX_CONTENEURS`], leur nombre.
pub fn conteneurs(c: Option<&Catalogue>, textes: &Textes, liste: &[ConteneurVue]) -> Vec<(String, String)> {
    let mut v = Vec::new();
    for k in liste.iter().take(MAX_CONTENEURS) {
        let masse = |&(r, q): &(u16, f32)| c.and_then(|c| c.ressource(IdRessource(r))).map_or(0.0, |t| t.masse * q);
        let kilos = k.contenu.iter().map(masse).sum::<f32>();
        v.push(("Conteneur plein".to_owned(), format!("{} kg", crate::nombres::arrondi(kilos))));
        for &(r, q) in &k.contenu {
            let (nom, q) = lot(c, textes, &[EmballeVue { ressource: r, caisses: 0.0, palettes: q }], (r, q));
            v.push((format!("– {nom}"), q));
        }
    }
    if let Some(reste) = liste.len().checked_sub(MAX_CONTENEURS).filter(|n| *n > 0) {
        v.push(("Autres conteneurs pleins".to_owned(), reste.to_string()));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::catalogue::{Contenu, Emballages, TypeConteneur, TypeEmballage, TypeRessource, UniteCompte};
    use beta1_common::geo::Pos;

    /// Un mur trop lourd pour tout colis, des palettes vides, des rations, des conteneurs vides.
    fn catalogue() -> Catalogue {
        let r =
            |id: &str, masse| TypeRessource { id: id.into(), unite: UniteCompte::Piece, masse, volume: 1.0, feu: 0.0 };
        let caisse = TypeEmballage { masse: 40.0, volume: 60.0, contenant: None, rapidite: 2.0, debit: 10.0 };
        let palette = TypeEmballage { masse: 1000.0, volume: 1500.0, contenant: Some(IdRessource(1)), ..caisse };
        let conteneur = TypeConteneur { masse: 13_500.0, volume: 33_000.0, vide: IdRessource(3), debit: 30.0 };
        Catalogue::new(Contenu {
            ressources: vec![r("mur", 3500.0), r("palettes", 25.0), r("rations", 2.0), r("vides", 2300.0)],
            emballages: Some(Emballages { caisse, palette, conteneur: Some(conteneur) }),
            ..Default::default()
        })
        .unwrap()
    }

    fn depot(conteneurs: Vec<ConteneurVue>) -> DepotVue {
        DepotVue {
            numero: 0,
            pos: Pos::new(100, 6800, 0.0, 0.0),
            rayon: 50.0,
            stocks: vec![(0, 4.0), (1, 12.0), (2, 2000.0)],
            emballes: vec![EmballeVue { ressource: 2, caisses: 30.0, palettes: 1200.0 }],
            conteneurs,
            mairie: false,
            ferme: false,
            ruine: None,
            navire: None,
            fosse: None,
        }
    }

    #[test]
    fn ce_qui_s_emballe_et_se_deballe() {
        let (c, d) = (catalogue(), depot(vec![]));
        let faire = |r| Travail::TOUS.map(|t| t.a_faire(&c, &d, r, true));
        assert_eq!(faire(2), [2000.0, 770.0, 800.0, 1200.0, 1230.0]);
        assert_eq!(faire(0), [4.0, 0.0, 0.0, 0.0, 0.0], "trop lourd : en vrac seulement");
        assert_eq!(faire(1), [12.0, 12.0, 0.0, 0.0, 0.0], "une palette ne se met pas sur palette");
        assert_eq!(faire(3), [0.0; 5], "aucun conteneur, ni plein ni vide");
        assert_eq!(Travail::Emballer(Colis::Palette).vides(&c, &d).as_deref(), Some("12 palettes vides"));
        assert_eq!(Travail::Emballer(Colis::Conteneur).vides(&c, &d).as_deref(), Some("0 conteneur vide"));
        assert_eq!(Travail::Emballer(Colis::Caisse).vides(&c, &d), None);
        assert_eq!((disponible(&d, 2), disponible(&d, 0), disponible(&d, 9)), (Some(800.0), Some(4.0), None));
        // 500 rations par palette, 20 par caisse ; les colis entamés comptent.
        assert_eq!(colis(Some(&c), &d.emballes, 2), " · 3 palettes, 2 caisses");
        assert_eq!(colis(Some(&c), &d.emballes, 0), "");
    }

    #[test]
    fn conteneurs_a_charger_a_ouvrir_et_a_lire() {
        let k = |contenu: &[(u16, f32)]| ConteneurVue { contenu: contenu.to_vec() };
        let (c, t) = (catalogue(), Textes::default());
        let d = depot(vec![k(&[(2, 600.0)]), k(&[(0, 1.0), (2, 100.0)])]);
        // Seul un camion à bras compte ce qui est en conteneurs.
        assert_eq!(Travail::Charger.lots(&c, &d, false), [(0, 4.0), (1, 12.0), (2, 2000.0)]);
        assert_eq!(Travail::Charger.lots(&c, &d, true), [(0, 5.0), (1, 12.0), (2, 2700.0)]);
        assert_eq!(Travail::Deballer.lots(&c, &d, false), [(2, 1230.0), (3, 2.0)], "deux conteneurs à ouvrir");
        let dans = [1, 0, 2].map(|r| dans_conteneurs(&d.conteneurs, r));
        assert_eq!(dans, ["", " · dans 1 conteneur", " · dans 2 conteneurs"]);
        let v = conteneurs(Some(&c), &t, &d.conteneurs);
        assert_eq!((v.len(), v[0].1.replace('\u{202f}', " ")), (5, "1 200 kg".to_owned()));
        assert!(v[1].0.starts_with("– ") && v[1].0.ends_with(" · 2 palettes") && v[1].1 == "600", "{v:?}");
        let v = conteneurs(Some(&c), &t, &vec![k(&[(2, 1.0)]); MAX_CONTENEURS + 3]);
        assert_eq!(v.last().map(|x| x.1.as_str()), Some("3"));
    }
}
