//! Effets du rendu (onglet « Effets » du menu d'options), chacun allumé ou éteint à part : leur nom, ce qu'ils font, leur
//! ligne du fichier des réglages graphiques. Logique pure ; leur rendu est dans [`crate::effets`].

/// Un effet du rendu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effet {
    /// Grandes plages et taches d'une teinte, usure des modèles.
    Bruit,
    /// Matières creusées par la lumière (normales).
    Relief,
    /// Matières plus ou moins lisses.
    Rugosite,
    /// Bord des ombres du soleil d'autant plus flou qu'il tombe loin.
    OmbresDouces,
    /// Recoins assombris (SSAO).
    Occlusion,
    /// Contours éclairés par le ciel et le soleil (Fresnel).
    Liseres,
    /// Lumière qui traverse les feuilles, la toile et la peau.
    Diffusion,
    /// Reflet du monde dans la mer.
    Reflets,
    /// Fond de l'eau peu profonde et filets de lumière.
    Caustiques,
    /// Halo des lumières vives.
    Bloom,
    /// Couleurs rendues comme un film (ACES).
    Aces,
    /// Hautes herbes près de la caméra.
    Herbes,
    /// Mer qui monte et descend, et les navires avec elle.
    Houle,
    /// Caméra qui tremble au souffle d'une explosion, au départ d'un gros calibre.
    Secousses,
    /// Éclaboussures et flaques de ceux qu'on abat.
    Sang,
}

impl Effet {
    /// Tous, dans l'ordre du menu.
    pub const TOUS: [Effet; 15] = [
        Effet::Bruit,
        Effet::Relief,
        Effet::Rugosite,
        Effet::OmbresDouces,
        Effet::Occlusion,
        Effet::Liseres,
        Effet::Diffusion,
        Effet::Reflets,
        Effet::Caustiques,
        Effet::Houle,
        Effet::Bloom,
        Effet::Aces,
        Effet::Herbes,
        Effet::Secousses,
        Effet::Sang,
    ];

    /// Clé du fichier des réglages.
    fn cle(self) -> &'static str {
        match self {
            Effet::Bruit => "effet-bruit",
            Effet::Relief => "effet-relief",
            Effet::Rugosite => "effet-rugosite",
            Effet::OmbresDouces => "effet-ombres-douces",
            Effet::Occlusion => "effet-occlusion",
            Effet::Liseres => "effet-liseres",
            Effet::Diffusion => "effet-diffusion",
            Effet::Reflets => "effet-reflets",
            Effet::Caustiques => "effet-caustiques",
            Effet::Bloom => "effet-bloom",
            Effet::Aces => "effet-aces",
            Effet::Herbes => "effet-herbes",
            Effet::Houle => "effet-houle",
            Effet::Secousses => "effet-secousses",
            Effet::Sang => "effet-sang",
        }
    }

    /// Nom dans le menu.
    pub fn nom(self) -> &'static str {
        match self {
            Effet::Bruit => "Nuances des surfaces",
            Effet::Relief => "Relief des matières",
            Effet::Rugosite => "Matières lisses ou mates",
            Effet::OmbresDouces => "Ombres douces",
            Effet::Occlusion => "Occlusion ambiante",
            Effet::Liseres => "Liserés de lumière",
            Effet::Diffusion => "Lumière à travers les feuilles",
            Effet::Reflets => "Reflets sur la mer",
            Effet::Caustiques => "Fond de l'eau et caustiques",
            Effet::Bloom => "Halo des lumières",
            Effet::Aces => "Couleurs de cinéma (ACES)",
            Effet::Herbes => "Hautes herbes",
            Effet::Houle => "Houle",
            Effet::Secousses => "Secousses de la caméra",
            Effet::Sang => "Sang",
        }
    }

    /// Note à côté de l'effet : ce qui le coupe, ou ce qu'il fait et ce qu'il coûte.
    pub fn note(self, ombres: bool, epilepsie: bool) -> &'static str {
        match self {
            Effet::Bruit => "plages et taches au sol, usure des véhicules",
            Effet::Relief => "murs, sols et vagues creusés par la lumière",
            Effet::Rugosite => "tôle, vitres et eau brillent, la terre non",
            Effet::OmbresDouces if !ombres => "sans effet : ombres coupées",
            Effet::OmbresDouces => "floues loin de ce qui les porte ; plus coûteuses",
            Effet::Occlusion => "recoins et pieds des murs plus sombres ; coûteuse",
            Effet::Liseres => "contours des unités et des arbres à contre-jour",
            Effet::Diffusion => "feuillages, toiles et peaux",
            Effet::Reflets => "la côte et les navires ; le plus coûteux, près de la mer",
            Effet::Caustiques => "au bord de la mer",
            Effet::Bloom if epilepsie => "coupé par le mode épilepsie",
            Effet::Bloom => "feux, fenêtres et lampes",
            Effet::Aces => "sinon, des teintes plus douces",
            Effet::Herbes => "de près, dans les prés et les landes ; plient au vent",
            Effet::Houle if epilepsie => "la mer et les navires montent et descendent, lentement",
            Effet::Houle => "la mer et les navires montent et descendent, selon la météo",
            Effet::Secousses if epilepsie => "coupées par le mode épilepsie",
            Effet::Secousses => "explosions et gros calibres, de près",
            Effet::Sang => "éclaboussures et flaques des zombies abattus, de près",
        }
    }
}

/// Les effets allumés.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effets(u16);

impl Default for Effets {
    /// Tous.
    fn default() -> Self {
        Effets((1 << Effet::TOUS.len()) - 1)
    }
}

impl Effets {
    /// Essais (`LBDF_EFFETS`) : les seuls effets de cette liste, leurs clés sans `effet-`, séparées par des virgules ; vide,
    /// aucun.
    pub(super) fn seuls(liste: &str) -> Effets {
        let voulus: Vec<&str> = liste.split(',').map(str::trim).collect();
        let mut x = Effets(0);
        for e in Effet::TOUS {
            x.mettre(e, e.cle().strip_prefix("effet-").is_some_and(|c| voulus.contains(&c)));
        }
        x
    }

    /// L'effet est-il allumé ?
    pub fn a(self, e: Effet) -> bool {
        self.0 & (1 << e as u16) != 0
    }

    /// Allume ou éteint un effet.
    pub fn mettre(&mut self, e: Effet, allume: bool) {
        self.0 = self.0 & !(1 << e as u16) | (u16::from(allume) << e as u16);
    }

    /// Leurs lignes du fichier des réglages.
    pub(super) fn ecrire(self) -> String {
        Effet::TOUS.iter().map(|&e| format!("{} = {}\n", e.cle(), super::oui(self.a(e)))).collect()
    }

    /// Lit une ligne du fichier, si elle est celle d'un effet et qu'elle dit oui ou non.
    pub(super) fn lire(&mut self, cle: &str, valeur: Option<bool>) {
        if let (Some(e), Some(v)) = (Effet::TOUS.into_iter().find(|e| e.cle() == cle), valeur) {
            self.mettre(e, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaque_effet_s_eteint_seul_et_se_relit() {
        for e in Effet::TOUS {
            let mut x = Effets::default();
            assert!(Effet::TOUS.into_iter().all(|e| x.a(e)));
            x.mettre(e, false);
            assert!(Effet::TOUS.into_iter().all(|autre| x.a(autre) == (autre != e)), "{e:?}");
            let mut lu = Effets::default();
            for ligne in x.ecrire().lines() {
                let (cle, v) = ligne.split_once(" = ").unwrap();
                lu.lire(cle, Some(v == "oui"));
            }
            assert_eq!(lu, x);
            x.mettre(e, true);
            assert_eq!(x, Effets::default());
        }
    }

    #[test]
    fn un_essai_choisit_ses_effets() {
        let allumes = |liste: &str| Effet::TOUS.into_iter().filter(|&e| Effets::seuls(liste).a(e)).collect::<Vec<_>>();
        assert_eq!(allumes(""), []);
        assert_eq!(allumes("reflets, bloom"), [Effet::Reflets, Effet::Bloom]);
    }

    #[test]
    fn une_ligne_illisible_ne_change_rien() {
        let mut x = Effets::default();
        x.lire("effet-bloom", None);
        x.lire("effet-inconnu", Some(false));
        assert_eq!(x, Effets::default());
    }
}
