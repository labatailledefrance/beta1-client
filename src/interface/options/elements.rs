//! Onglet « Interface utilisateur » des options : chaque élément de l'écran de jeu ([`Element`]), sur une ligne : sa case
//! (montré ou caché) et son nom, puis son échelle, au curseur ou d'un cran par les deux boutons. Tout s'applique tout de
//! suite : l'interface se règle derrière le menu.
//!
//! La liste suit [`Element::TOUS`] : un élément de plus y a sa ligne sans rien écrire ici.

use super::*;
use crate::calques::{Allumer, Calques};
use crate::interface::echelons::{graduer, vise};
use crate::interface::gabarit::{Gabarit, couche};
use crate::options::elements::{ECHELLE, Element, Elements, Masquage};

/// Largeur de la piste, de ses deux boutons, du nom et de la valeur (px).
const PISTE: f32 = 120.0;
const PAS: f32 = 30.0;
const NOM: f32 = 184.0;
const VALEUR: f32 = 92.0;

/// Le curseur d'échelle d'un élément.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Piste(pub(super) Element);

/// Crans du curseur, du plus petit au plus grand.
const CRANS: u8 = ((ECHELLE.1 - ECHELLE.0) / ECHELLE.2) as u8;
/// Cran de l'échelle par défaut, le seul repère de la piste.
const PLEIN: u8 = ((100 - ECHELLE.0) / ECHELLE.2) as u8;

/// Échelle (%) au cran `k`.
fn pourcent(k: u8) -> u16 {
    ECHELLE.0 + u16::from(k) * ECHELLE.2
}

/// Cran d'une échelle (%).
fn cran(pourcent: u16) -> u8 {
    (pourcent.clamp(ECHELLE.0, ECHELLE.1) - ECHELLE.0).div_euclid(ECHELLE.2) as u8
}

/// Ce que l'onglet change.
#[derive(SystemParam)]
pub(super) struct ReglagesElements<'w> {
    elements: Res<'w, Elements>,
    calques: Res<'w, Calques>,
    regler: MessageWriter<'w, Regler<Elements>>,
    allumer: MessageWriter<'w, Allumer>,
}

impl ReglagesElements<'_> {
    /// Un cran de plus ou de moins.
    pub(super) fn changer(&mut self, e: Element, sens: i32) {
        self.porter(e, i32::from(self.elements.echelle(e)) + sens * i32::from(ECHELLE.2));
    }

    /// Met l'échelle à `pourcent`, si elle n'y est pas.
    fn porter(&mut self, e: Element, pourcent: i32) {
        let mut r = self.elements.clone();
        r.regler(e, pourcent);
        if r != *self.elements {
            self.regler.write(Regler(r));
        }
    }

    /// Montre l'élément, ou le cache. Ceux qui sont aussi un filtre de la carte se règlent dans les calques.
    pub(super) fn basculer(&mut self, e: Element) {
        if let Some(c) = couche(e) {
            self.allumer.write(Allumer(c, !self.calques.allumee(c)));
            return;
        }
        let mut r = self.elements.clone();
        r.cocher(e, !r.coche(e));
        self.regler.write(Regler(r));
    }

    /// Tout à 100 %, tout montré.
    pub(super) fn retablir(&mut self) {
        self.regler.write(Regler(Elements::default()));
        for c in Element::TOUS.into_iter().filter_map(couche) {
            self.allumer.write(Allumer(c, true));
        }
    }
}

/// Tire le curseur d'un élément : il le suit jusqu'à ce que le joueur lâche, même hors de la piste.
pub(super) fn tirer(
    (souris, menu): (Res<ButtonInput<MouseButton>>, Res<Menu>),
    pistes: Query<(&Piste, &RelativeCursorPosition)>,
    mut reglages: ReglagesElements,
    mut tire: Local<Option<Element>>,
) {
    if !menu.ouvert || !souris.pressed(MouseButton::Left) {
        *tire = None;
        return;
    }
    if souris.just_pressed(MouseButton::Left) {
        *tire = pistes.iter().find(|(_, r)| r.cursor_over()).map(|(p, _)| p.0);
    }
    let Some(e) = *tire else { return };
    // Refaite à chaque cran, la piste ne sait où est le curseur qu'à l'image suivante.
    let ou = pistes.iter().find(|(p, _)| p.0 == e).and_then(|(_, r)| r.normalized);
    if let Some(p) = ou {
        reglages.porter(e, i32::from(pourcent(vise(p.x + 0.5, CRANS))));
    }
}

/// Ce que montre l'onglet.
#[derive(SystemParam)]
pub(super) struct Etat<'w> {
    elements: Res<'w, Elements>,
    calques: Res<'w, Calques>,
    gabarit: Res<'w, Gabarit>,
}

impl Etat<'_> {
    /// L'onglet est à refaire.
    pub(super) fn change(&self) -> bool {
        self.elements.is_changed() || self.calques.is_changed() || self.gabarit.is_changed()
    }

    /// Sa case est cochée ; `None` : il n'en a pas.
    fn coche(&self, e: Element) -> Option<bool> {
        match e.masquage() {
            Masquage::Jamais => None,
            _ => Some(couche(e).map_or(self.elements.coche(e), |c| self.calques.allumee(c))),
        }
    }

    /// Son échelle, en mots : la voulue, ou celle où la fenêtre l'arrête.
    fn valeur(&self, e: Element) -> String {
        valeur(self.elements.echelle(e), self.gabarit.facteur(e))
    }
}

/// L'échelle voulue (%), ou celle où la fenêtre l'arrête (`facteur`).
fn valeur(voulue: u16, facteur: f32) -> String {
    let appliquee = (facteur * 100.0).round() as u16;
    if appliquee < voulue { format!("{appliquee} % max") } else { format!("{voulue} %") }
}

/// L'onglet, sur deux colonnes.
pub(super) fn onglet(c: &mut ChildSpawnerCommands, etat: &Etat) {
    c.spawn(texte("Une case décochée cache l'élément. Un panneau caché s'ouvre encore avec sa touche.", 18.0, DOUX));
    c.spawn(texte("« max » : plus grand, il couvrirait son voisin ou sortirait de l'écran.", 18.0, DOUX));
    let moitie = Element::TOUS.len().div_ceil(2);
    c.spawn(Node { column_gap: px(20), ..default() }).with_children(|cols| {
        for colonne in Element::TOUS.chunks(moitie) {
            let noeud = Node { flex_direction: FlexDirection::Column, row_gap: px(4), ..default() };
            cols.spawn(noeud).with_children(|col| {
                for &e in colonne {
                    ligne_element(col, e, etat);
                }
            });
        }
    });
}

/// La ligne d'un élément : case et nom, ‹, curseur, ›, échelle.
fn ligne_element(c: &mut ChildSpawnerCommands, e: Element, etat: &Etat) {
    c.spawn(Node { column_gap: px(6), align_items: AlignItems::Center, ..default() }).with_children(|l| {
        let coche = etat.coche(e);
        let (fond, plein) = interrupteur(coche.unwrap_or(false));
        let nom = Node {
            width: px(NOM),
            min_height: px(30),
            padding: UiRect::axes(px(8), px(1)),
            column_gap: px(8),
            align_items: AlignItems::Center,
            ..default()
        };
        let mut tete = l.spawn(nom);
        // Sans case, le nom seul : il ne se cache pas.
        if coche.is_some() {
            tete.insert((Clic::Montrer(e), RelativeCursorPosition::default(), BackgroundColor(fond)));
        }
        tete.with_children(|t| {
            if coche.is_some() {
                t.spawn(case()).insert(BackgroundColor(plein));
            }
            t.spawn(texte(e.nom(), 18.0, PAPIER));
        });
        l.spawn(bouton(Clic::Moins(Ligne::Element(e)), "‹".to_owned(), PAS, false));
        let piste = Node { width: px(PISTE), height: px(24), margin: UiRect::horizontal(px(6)), ..default() };
        l.spawn((Piste(e), RelativeCursorPosition::default(), piste))
            .with_children(|p| graduer(p, cran(etat.elements.echelle(e)), CRANS, [PLEIN]));
        l.spawn(bouton(Clic::Plus(Ligne::Element(e)), "›".to_owned(), PAS, false));
        l.spawn((Node { width: px(VALEUR), ..default() }, children![texte(etat.valeur(e), 18.0, PAPIER)]));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_piste_va_d_un_bout_a_l_autre_des_echelles() {
        assert_eq!((pourcent(0), pourcent(PLEIN), pourcent(CRANS)), (ECHELLE.0, 100, ECHELLE.1));
        for k in 0..=CRANS {
            assert_eq!(cran(pourcent(k)), k);
        }
        assert_eq!((cran(0), cran(9_000)), (0, CRANS));
        // Tirée au tiers, puis hors de la piste.
        assert_eq!([1.0 / 3.0, -2.0, 4.0].map(|x| pourcent(vise(x, CRANS))), [100, 50, 200]);
    }

    #[test]
    fn une_echelle_bornee_le_dit() {
        assert_eq!(valeur(150, 1.5), "150 %");
        assert_eq!(valeur(200, 1.35), "135 % max");
        assert_eq!(valeur(50, 0.5), "50 %");
    }
}
