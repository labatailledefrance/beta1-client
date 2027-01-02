//! Charte « encre et bleu horizon » : l'encre bleu-noir des cartes
//! d'état-major, le papier, le bleu horizon des amis, le vermillon des
//! zombies, le cuivre de ce qui demande attention. Panneaux en cartouches à
//! double filet ; VT323 pour le texte, Jersey 10 pour les titres (celles du site) ;
//! OpenDyslexic partout avec l'option d'accessibilité. Contraste élevé : les couleurs
//! des nœuds passent par [`fond_contraste`], [`texte_contraste`] et [`trait_contraste`]
//! (`interface::acces`).

use crate::polices::{Police, Polices};
use bevy::prelude::*;
use bevy::text::{FontFeatureTag, FontFeatures, FontSize, FontSmoothing};
use bevy::ui::RelativeCursorPosition;

/// Texte posé sur la carte, le monde ou la scène du menu (lieu, commune, état du serveur) :
/// sur fond uni en contraste élevé. Il porte un `BackgroundColor`, transparent sinon.
#[derive(Component)]
pub struct EtiquetteCarte;

/// Nœud que le contraste élevé laisse tel quel (cadre de sélection : le monde se voit au travers).
#[derive(Component)]
pub struct SansContraste;

pub const fn rgb(c: u32) -> Color {
    Color::srgb(((c >> 16) & 0xff) as f32 / 255.0, ((c >> 8) & 0xff) as f32 / 255.0, (c & 0xff) as f32 / 255.0)
}

/// Encre : fond des panneaux.
pub const ENCRE: Color = rgb(0x0f141a);
pub const PANNEAU: Color = Color::srgba(15.0 / 255.0, 20.0 / 255.0, 26.0 / 255.0, 0.92);
/// Fond d'une carte, d'un bouton.
pub const CADRE: Color = rgb(0x171e27);
/// Fond d'un élément choisi.
pub const ACTIF: Color = rgb(0x1f2833);
pub const TRAIT: Color = rgb(0x2e3a47);
pub const TRAIT_CLAIR: Color = rgb(0x56677a);
pub const PAPIER: Color = rgb(0xece4d0);
pub const DOUX: Color = rgb(0x97a1aa);
/// Texte éteint (ordre impossible).
pub const ETEINT: Color = rgb(0x4a5562);
/// Touches du clavier : papier, texte à l'encre.
pub const TOUCHE: Color = rgb(0xbdb6a3);
pub const AMI: Color = rgb(0x86a3c9);
pub const AMI_FOND: Color = rgb(0x22344a);
pub const ZOMBIE: Color = rgb(0xc4402e);
pub const CHASSE: Color = rgb(0xff6a3f);
pub const CUIVRE: Color = rgb(0xcf8a5b);
/// Alertes, pour daltoniens : le jaune d'Okabe et Ito, loin du vermillon des zombies.
pub const ALERTE_DALTONIEN: Color = rgb(0xf0e442);

/// Couleur des alertes : cuivre, ou jaune avec les couleurs pour daltoniens.
pub fn alerte() -> Color {
    if crate::accessibilite::daltonisme() { ALERTE_DALTONIEN } else { CUIVRE }
}
pub const KO: Color = rgb(0xff9a85);

/// Taille d'OpenDyslexic pour une taille de la charte : ses lettres sont bien plus larges
/// et plus hautes que celles de VT323 et de Jersey 10, à taille égale.
pub const DYSLEXIE: f32 = 0.68;

/// Style d'un texte de l'interface : police et taille (px).
#[derive(Component, Clone, Copy, PartialEq)]
pub enum Style {
    Texte(f32),
    Titre(f32),
}

/// Police d'un style : OpenDyslexic si l'option est prise (`dyslexie`) et la police chargée,
/// sinon celle de la charte si chargée, sinon le repli.
pub fn police(
    style: Style,
    polices: Option<&Polices>,
    prete: impl Fn(&Handle<Font>) -> bool,
    repli: &Handle<Font>,
    dyslexie: bool,
) -> TextFont {
    let taille_style = match style {
        Style::Texte(t) | Style::Titre(t) => t,
    };
    if dyslexie
        && let Some(p) = polices
        && prete(&p.dyslexie)
    {
        // Police dessinée, pas en pixels : lissée.
        let mut f =
            TextFont::from_font_size(FontSize::Px((taille_style * DYSLEXIE).round())).with_font(p.dyslexie.clone());
        f.font_smoothing = FontSmoothing::AntiAliased;
        return f;
    }
    let (h, taille) = match (style, polices) {
        (Style::Texte(t), Some(p)) if prete(&p.texte) => (p.texte.clone(), t),
        (Style::Titre(t), Some(p)) if prete(&p.titre) => (p.titre.clone(), t),
        // DotGothic16 : 16 px, sa taille native, quel que soit le style.
        _ => (repli.clone(), 16.0),
    };
    let mut f = TextFont::from_font_size(FontSize::Px(taille)).with_font(h);
    f.font_smoothing = FontSmoothing::None;
    // « Griffon », « Raffinerie » : une ligature tasserait deux ou trois lettres dans la largeur d'une seule.
    f.font_features = FontFeatures::builder().set(FontFeatureTag::STANDARD_LIGATURES, 0).build();
    f
}

/// Texte d'aide plus clair (contraste élevé).
pub const DOUX_CONTRASTE: Color = rgb(0xc9cfd5);
/// Texte éteint plus clair (contraste élevé) : lisible, encore distinct du texte courant.
pub const ETEINT_CONTRASTE: Color = rgb(0x8c96a1);
/// Filets plus clairs (contraste élevé) : au moins 3:1 sur l'encre (WCAG 1.4.11).
pub const TRAIT_CONTRASTE: Color = rgb(0x8796a6);
pub const TRAIT_CLAIR_CONTRASTE: Color = rgb(0xb4c0cc);

/// Fond d'un nœud en contraste élevé : opaque (sauf l'invisible).
pub fn fond_contraste(c: Color) -> Color {
    let a = c.alpha();
    if a > 0.05 && a < 1.0 { c.with_alpha(1.0) } else { c }
}

/// Couleur d'un texte en contraste élevé : les gris d'aide et éteints, éclaircis.
pub fn texte_contraste(c: Color) -> Color {
    if c == DOUX {
        DOUX_CONTRASTE
    } else if c == ETEINT {
        ETEINT_CONTRASTE
    } else {
        c
    }
}

/// Couleur d'un filet en contraste élevé : les filets sombres, éclaircis.
pub fn trait_contraste(c: Color) -> Color {
    if c == TRAIT {
        TRAIT_CONTRASTE
    } else if c == TRAIT_CLAIR {
        TRAIT_CLAIR_CONTRASTE
    } else {
        c
    }
}

/// Texte de l'interface.
pub fn texte(t: impl Into<String>, taille: f32, couleur: Color) -> impl Bundle {
    (Text::new(t), Style::Texte(taille), TextColor(couleur))
}

/// Titre (Jersey 10), en capitales.
pub fn titre(t: &str, taille: f32) -> impl Bundle {
    (Text::new(t.to_uppercase()), Style::Titre(taille), TextColor(PAPIER))
}

/// Montre `n`, son coin en haut à gauche à `coin` (px d'interface). Rien ne s'écrit quand rien ne change : un `Node`
/// touché fait refaire sa mise en page.
pub fn placer(n: &mut Mut<Node>, coin: Vec2) {
    let voulu = (Display::Flex, px(coin.x), px(coin.y));
    if (n.display, n.left, n.top) != voulu {
        (n.display, n.left, n.top) = voulu;
    }
}

/// Cache `n`, sans l'écrire s'il l'est déjà.
pub fn cacher(n: &mut Mut<Node>) {
    if n.display != Display::None {
        n.display = Display::None;
    }
}

/// Cartouche, filet extérieur : `node` porte la position et la taille.
pub fn cartouche(mut node: Node) -> impl Bundle {
    node.border = UiRect::all(px(1));
    node.padding = UiRect::all(px(3));
    (node, BackgroundColor(PANNEAU), BorderColor::all(TRAIT_CLAIR))
}

/// Cartouche, filet intérieur, qui contient le panneau ; il remplit la cartouche (un panneau de
/// largeur fixe n'a pas de bande vide à droite).
pub fn interieur(padding: UiRect, direction: FlexDirection, gap: f32) -> impl Bundle {
    (
        Node {
            flex_grow: 1.0,
            border: UiRect::all(px(1)),
            padding,
            flex_direction: direction,
            row_gap: px(gap),
            column_gap: px(gap),
            ..default()
        },
        BorderColor::all(TRAIT),
    )
}

/// Une ligne d'un menu, cliquable, sur `largeur` % du menu.
pub fn ligne(largeur: f32) -> impl Bundle {
    (
        RelativeCursorPosition::default(),
        Node {
            width: percent(largeur),
            padding: UiRect::axes(px(8), px(1)),
            border: UiRect::all(px(1)),
            column_gap: px(8),
            align_items: AlignItems::Center,
            ..default()
        },
        BackgroundColor(CADRE),
        BorderColor::all(TRAIT),
    )
}

/// Case d'un interrupteur, vide ; pleine quand il est allumé (la forme le dit, pas seulement la
/// couleur, C-08).
pub fn case() -> impl Bundle {
    (
        Node { width: px(12), height: px(12), flex_shrink: 0.0, border: UiRect::all(px(1)), ..default() },
        BackgroundColor(Color::NONE),
        BorderColor::all(PAPIER),
    )
}

/// Fonds de la ligne et de la case d'un interrupteur, allumé ou éteint.
pub fn interrupteur(allume: bool) -> (Color, Color) {
    if allume { (AMI_FOND, PAPIER) } else { (CADRE, Color::NONE) }
}

/// Touche de clavier : « T », « F1 », « clic dr. ».
pub fn touche(t: &str) -> impl Bundle {
    (
        Node { padding: UiRect::axes(px(4), px(0)), ..default() },
        BackgroundColor(TOUCHE),
        children![(Text::new(t), Style::Texte(16.0), TextColor(ENCRE))],
    )
}

/// Polices de l'interface, sans lissage : celles de la charte (VT323, Jersey 10)
/// dès qu'elles sont chargées, DotGothic16 en attendant ou si la publication
/// d'assets ne les a pas. Un texte sans style de la charte prend le texte courant.
pub(crate) fn apply_font(
    police: Option<Res<Police>>,
    polices: Option<Res<Polices>>,
    fonts: Res<Assets<Font>>,
    acces: Res<crate::accessibilite::Accessibilite>,
    mut textes: Query<(&mut TextFont, Option<&crate::charte::Style>)>,
    mut pretes: Local<(bool, bool, bool, bool, bool)>,
) {
    use crate::charte::{Style, police as choisir};
    let Some(police) = police else { return };
    let charge = |h: &Handle<Font>| fonts.contains(h);
    let etat = (
        charge(&police.0),
        polices.as_ref().is_some_and(|p| charge(&p.texte)),
        polices.as_ref().is_some_and(|p| charge(&p.titre)),
        polices.as_ref().is_some_and(|p| charge(&p.dyslexie)),
        acces.dyslexie,
    );
    if !etat.0 {
        return;
    }
    // Une police de plus est prête, ou l'option a changé : tous les textes ; sinon, ceux
    // apparus depuis.
    let tous = etat != *pretes;
    *pretes = etat;
    for (mut f, style) in &mut textes {
        if !tous && !f.is_added() {
            continue;
        }
        *f = choisir(*style.unwrap_or(&Style::Texte(20.0)), polices.as_deref(), charge, &police.0, acces.dyslexie);
    }
}
