//! Éléments de l'interface du jeu (onglet « Interface utilisateur » du menu d'options, fichier de préférences
//! `interface`) : chacun a son échelle, et se montre ou se cache. Logique pure : la liste, les bornes, la lecture et
//! l'écriture du fichier. Leur place à l'écran est dans `interface::gabarit`, leur onglet dans
//! `interface::options::elements`.
//!
//! **Un élément de plus** : une ligne dans [`Element`], [`Element::TOUS`] et chaque `match` (le compilateur les
//! demande), puis `Element::…` posé sur la racine du bloc. Un essai de l'application entière refuse toute racine qui n'en
//! porte pas.
//!
//! L'échelle d'un élément multiplie l'échelle générale de l'accessibilité ([`crate::accessibilite::echelle_de`]). Ce que
//! lisent les couches du monde est publié dans des atomiques ([`publier`]), comme les autres réglages partagés.

use std::sync::atomic::{AtomicU32, Ordering};

use bevy::prelude::{Component, Resource};

use super::reglages::Preference;

/// Échelle d'un élément (%) : bornes, pas.
pub const ECHELLE: (u16, u16, u16) = (50, 200, 10);
/// Échelle par défaut (%).
const PLEINE: u16 = 100;
/// Nombre d'éléments.
pub(crate) const COMPTE: usize = Element::TOUS.len();

/// Un bloc de l'interface du jeu ; en composant, sur la racine de ce bloc.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Element {
    /// Heure, météo, totaux, état du serveur.
    Bandeau,
    /// Barre des affichages.
    Barre,
    Minicarte,
    /// Curseur d'échelon, au bord de l'écran.
    Echelons,
    /// Boussole de la vue directe.
    Boussole,
    Selection,
    Ordres,
    /// Listes qu'ouvre un ordre ou un clic : fret, chargement, contenu d'un véhicule.
    Listes,
    Armement,
    Construction,
    Logistique,
    Dissuasion,
    Votes,
    /// Alertes en cours, à droite.
    Alertes,
    /// Journal des alertes (F5).
    Journal,
    Filtres,
    Encyclopedie,
    Previsions,
    Organigramme,
    Territoires,
    Production,
    Discussion,
    /// Confirmation des ordres et annonces, sous le bandeau.
    Annonces,
    /// Rappel des clics, en bas à gauche.
    Aide,
    /// Bulles de ce que survole le curseur, dans le monde.
    Bulles,
    /// Noms des lieux et des communes, sur la carte.
    Noms,
    /// Étiquettes dans le monde : constructions, bâtiments occupés, dépôts, signaux.
    Etiquettes,
    /// Icônes des unités et des chantiers, dans le monde.
    Icones,
    /// Barres de progression au-dessus des unités et des chantiers.
    Avancement,
}

/// Ce que fait la case d'un élément.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Masquage {
    /// Tout le bloc disparaît.
    Bloc,
    /// Un panneau que le joueur ouvre lui-même : seul son bouton quitte la barre du bas. Sa touche (F2 à F10) l'ouvre
    /// encore, et le bouton est là tant que le panneau est ouvert.
    Bouton,
    /// Comme [`Masquage::Bloc`], mais c'est déjà un filtre de la carte : la case et le menu Filtres disent la même chose,
    /// que gardent les calques.
    Calque,
    /// Pas de case. Un vote engage toute la partie ; une liste vient d'un ordre que le joueur donne, et l'attend.
    Jamais,
}

impl Element {
    /// Tous, dans l'ordre de l'onglet : le numéro de chacun est sa place ici.
    pub const TOUS: [Element; 29] = [
        Element::Bandeau,
        Element::Barre,
        Element::Minicarte,
        Element::Echelons,
        Element::Boussole,
        Element::Selection,
        Element::Ordres,
        Element::Listes,
        Element::Armement,
        Element::Construction,
        Element::Logistique,
        Element::Dissuasion,
        Element::Votes,
        Element::Alertes,
        Element::Journal,
        Element::Filtres,
        Element::Encyclopedie,
        Element::Previsions,
        Element::Organigramme,
        Element::Territoires,
        Element::Production,
        Element::Discussion,
        Element::Annonces,
        Element::Aide,
        Element::Bulles,
        Element::Noms,
        Element::Etiquettes,
        Element::Icones,
        Element::Avancement,
    ];

    /// Clé du fichier de préférences : elle ne change plus.
    pub fn id(self) -> &'static str {
        match self {
            Element::Bandeau => "bandeau",
            Element::Barre => "barre",
            Element::Minicarte => "minicarte",
            Element::Echelons => "echelons",
            Element::Boussole => "boussole",
            Element::Selection => "selection",
            Element::Ordres => "ordres",
            Element::Listes => "listes",
            Element::Armement => "armement",
            Element::Construction => "construction",
            Element::Logistique => "logistique",
            Element::Dissuasion => "dissuasion",
            Element::Votes => "votes",
            Element::Alertes => "alertes",
            Element::Journal => "journal",
            Element::Filtres => "filtres",
            Element::Encyclopedie => "encyclopedie",
            Element::Previsions => "previsions",
            Element::Organigramme => "organigramme",
            Element::Territoires => "territoires",
            Element::Production => "production",
            Element::Discussion => "discussion",
            Element::Annonces => "annonces",
            Element::Aide => "aide",
            Element::Bulles => "bulles",
            Element::Noms => "noms",
            Element::Etiquettes => "etiquettes",
            Element::Icones => "icones",
            Element::Avancement => "avancement",
        }
    }

    /// Nom dans l'onglet.
    pub fn nom(self) -> &'static str {
        match self {
            Element::Bandeau => "Bandeau du haut",
            Element::Barre => "Barre du bas",
            Element::Minicarte => "Minicarte",
            Element::Echelons => "Curseur d'échelon",
            Element::Boussole => "Boussole",
            Element::Selection => "Sélection",
            Element::Ordres => "Ordres",
            Element::Listes => "Listes de chargement",
            Element::Armement => "Armement",
            Element::Construction => "Construction",
            Element::Logistique => "Logistique",
            Element::Dissuasion => "Dissuasion",
            Element::Votes => "Votes",
            Element::Alertes => "Alertes",
            Element::Journal => "Journal des alertes",
            Element::Filtres => "Filtres",
            Element::Encyclopedie => "Encyclopédie",
            Element::Previsions => "Prévisions",
            Element::Organigramme => "Organigramme",
            Element::Territoires => "Territoires",
            Element::Production => "Production",
            Element::Discussion => "Discussion",
            Element::Annonces => "Annonces",
            Element::Aide => "Aide des clics",
            Element::Bulles => "Bulles au survol",
            Element::Noms => "Noms des lieux",
            Element::Etiquettes => "Étiquettes",
            Element::Icones => "Icônes des unités",
            Element::Avancement => "Barres d'avancement",
        }
    }

    /// Ce que fait sa case.
    pub fn masquage(self) -> Masquage {
        match self {
            Element::Bandeau
            | Element::Barre
            | Element::Echelons
            | Element::Boussole
            | Element::Selection
            | Element::Ordres
            | Element::Armement
            | Element::Alertes
            | Element::Discussion
            | Element::Annonces
            | Element::Aide
            | Element::Bulles
            | Element::Noms
            | Element::Etiquettes
            | Element::Icones => Masquage::Bloc,
            Element::Construction
            | Element::Logistique
            | Element::Dissuasion
            | Element::Journal
            | Element::Filtres
            | Element::Encyclopedie
            | Element::Previsions
            | Element::Organigramme
            | Element::Territoires
            | Element::Production => Masquage::Bouton,
            Element::Minicarte | Element::Avancement => Masquage::Calque,
            Element::Listes | Element::Votes => Masquage::Jamais,
        }
    }

    /// Son bit, dans un jeu d'éléments.
    pub(crate) fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Ce que le joueur a choisi pour chaque élément.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct Elements {
    /// Échelles (%), dans l'ordre d'[`Element::TOUS`].
    echelles: [u16; COMPTE],
    /// Éléments cachés, un bit chacun.
    caches: u32,
}

impl Default for Elements {
    /// Tous montrés, à 100 %.
    fn default() -> Self {
        Elements { echelles: [PLEINE; COMPTE], caches: 0 }
    }
}

/// L'échelle permise la plus proche : dans les bornes, sur un pas.
fn borner(pourcent: i32) -> u16 {
    let (bas, haut, pas) = (i32::from(ECHELLE.0), i32::from(ECHELLE.1), i32::from(ECHELLE.2));
    let p = pourcent.clamp(bas, haut);
    // Dans les bornes : la conversion ne coupe rien.
    (bas + (p - bas + pas / 2) / pas * pas) as u16
}

impl Elements {
    /// Échelle voulue (%).
    pub fn echelle(&self, e: Element) -> u16 {
        self.echelles[e as usize]
    }

    /// Règle l'échelle (%), ramenée dans ses bornes.
    pub fn regler(&mut self, e: Element, pourcent: i32) {
        self.echelles[e as usize] = borner(pourcent);
    }

    /// Sa case est cochée. Un élément sans case l'est toujours ; un calque aussi, sa case est ailleurs.
    pub fn coche(&self, e: Element) -> bool {
        self.caches & e.bit() == 0
    }

    /// Coche ou décoche sa case, s'il en a une ici.
    pub fn cocher(&mut self, e: Element, montre: bool) {
        if matches!(e.masquage(), Masquage::Bloc | Masquage::Bouton) {
            self.caches = if montre { self.caches & !e.bit() } else { self.caches | e.bit() };
        }
    }

    /// Depuis le fichier. Une clé inconnue, un mot qui n'est pas un nombre : la ligne est ignorée ; une échelle hors des
    /// bornes y est ramenée.
    pub fn lire(texte: &str) -> Elements {
        let mut r = Elements::default();
        for l in texte.lines() {
            let Some((cle, v)) = l.split_once('=') else { continue };
            let (cle, v) = (cle.trim(), v.trim());
            let de = |id: &str| Element::TOUS.into_iter().find(|e| e.id() == id);
            if let Some(e) = cle.strip_prefix("echelle-").and_then(de) {
                if let Ok(p) = v.parse::<i32>() {
                    r.regler(e, p);
                }
            } else if let Some(e) = cle.strip_prefix("montrer-").and_then(de) {
                r.cocher(e, v != "non");
            }
        }
        r
    }

    /// Pour le fichier : deux lignes par élément.
    pub fn ecrire(&self) -> String {
        let ligne = |e: Element| {
            let montre = super::oui(self.coche(e));
            format!("echelle-{0} = {1}\nmontrer-{0} = {montre}\n", e.id(), self.echelle(e))
        };
        Element::TOUS.into_iter().map(ligne).collect()
    }
}

impl Preference for Elements {
    const FICHIER: &'static str = "interface";
    fn relire(texte: &str) -> Elements {
        Elements::lire(texte)
    }
    fn garder(&self) -> String {
        self.ecrire()
    }
}

/// Facteurs appliqués, et éléments montrés : lus par les couches du monde, écrits par l'interface du jeu seule. Au
/// menu et dans l'éditeur, tout est montré à 100 %.
static FACTEURS: [AtomicU32; COMPTE] = [const { AtomicU32::new(1f32.to_bits()) }; COMPTE];
static MONTRES: AtomicU32 = AtomicU32::new(u32::MAX);

/// Publie les facteurs appliqués et les éléments montrés, un bit chacun.
pub(crate) fn publier(facteurs: &[f32; COMPTE], montres: u32) {
    for (a, f) in FACTEURS.iter().zip(facteurs) {
        a.store(f.to_bits(), Ordering::Relaxed);
    }
    MONTRES.store(montres, Ordering::Relaxed);
}

/// Facteur appliqué à un élément, en plus de l'échelle générale.
pub fn facteur(e: Element) -> f32 {
    f32::from_bits(FACTEURS[e as usize].load(Ordering::Relaxed))
}

/// L'élément est montré.
pub fn montre(e: Element) -> bool {
    MONTRES.load(Ordering::Relaxed) & e.bit() != 0
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn chaque_element_a_sa_place_sa_cle_et_son_nom() {
        for (k, e) in Element::TOUS.into_iter().enumerate() {
            assert_eq!(e as usize, k, "{e:?} n'est pas à sa place dans la liste");
        }
        let cles: BTreeSet<_> = Element::TOUS.into_iter().map(Element::id).collect();
        let noms: BTreeSet<_> = Element::TOUS.into_iter().map(Element::nom).collect();
        assert_eq!((cles.len(), noms.len()), (COMPTE, COMPTE), "deux éléments se confondent");
        const { assert!(COMPTE <= 32, "un bit chacun") };
    }

    #[test]
    fn par_defaut_tout_est_montre_a_cent_pour_cent() {
        let r = Elements::default();
        assert!(Element::TOUS.into_iter().all(|e| r.echelle(e) == 100 && r.coche(e)));
        assert_eq!(Elements::lire(""), r);
        // Avant tout réglage, les couches du monde lisent la même chose.
        assert!(Element::TOUS.into_iter().all(|e| facteur(e) == 1.0 && montre(e)));
    }

    #[test]
    fn une_echelle_reste_dans_ses_bornes_et_sur_un_pas() {
        assert_eq!(
            [-40, 0, 49, 50, 54, 55, 100, 199, 200, 9_000].map(borner),
            [50, 50, 50, 50, 50, 60, 100, 200, 200, 200]
        );
        let mut r = Elements::default();
        r.regler(Element::Minicarte, 150);
        assert_eq!((r.echelle(Element::Minicarte), r.echelle(Element::Barre)), (150, 100));
    }

    #[test]
    fn le_fichier_rend_ce_qu_il_garde() {
        let mut r = Elements::default();
        for (k, e) in Element::TOUS.into_iter().enumerate() {
            r.regler(e, 50 + 10 * (k as i32 % 16));
            r.cocher(e, !k.is_multiple_of(3));
        }
        assert_eq!(Elements::lire(&r.ecrire()), r);
    }

    #[test]
    fn un_fichier_abime_ne_casse_rien() {
        let lu = Elements::lire(
            "\u{0}\nrien\n = \nechelle- = 80\nechelle-inconnu = 80\nechelle-barre = grand\nechelle-ordres = 100000000000\n\
             echelle-selection = 9999\n echelle-aide=-3 \nechelle-minicarte = 128\nmontrer-aide = non\nmontrer-alertes = peut-être",
        );
        let mut attendu = Elements::default();
        attendu.regler(Element::Selection, 200);
        attendu.regler(Element::Aide, 50);
        attendu.regler(Element::Minicarte, 130);
        attendu.cocher(Element::Aide, false);
        assert_eq!(lu, attendu);
    }

    #[test]
    fn les_votes_et_les_listes_ne_se_cachent_pas() {
        let mut r = Elements::default();
        for e in [Element::Votes, Element::Listes] {
            r.cocher(e, false);
            assert!(r.coche(e), "{e:?}");
        }
        // Un fichier écrit à la main non plus.
        assert!(Elements::lire("montrer-votes = non").coche(Element::Votes));
        // Un calque se règle dans les calques, seuls à le garder.
        r.cocher(Element::Minicarte, false);
        assert_eq!(r, Elements::default());
    }

    #[test]
    fn ce_qui_est_publie_se_relit() {
        let mut f = [1.0; COMPTE];
        f[Element::Icones as usize] = 1.5;
        publier(&f, !Element::Bulles.bit());
        assert_eq!((facteur(Element::Icones), facteur(Element::Noms)), (1.5, 1.0));
        assert!(!montre(Element::Bulles) && montre(Element::Icones));
    }
}
