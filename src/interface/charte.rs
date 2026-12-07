//! Charte « encre et bleu horizon » : l'encre bleu-noir des cartes
//! d'état-major, le papier, le bleu horizon des amis, le vermillon des
//! zombies, le cuivre de ce qui demande attention. Panneaux en cartouches à
//! double filet ; VT323 pour le texte, Jersey 10 pour les titres (celles du site).

use bevy::prelude::*;
use bevy::text::{FontSize, FontSmoothing};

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
/// Bleu Europe : symboles des unités sur la carte et le globe, cerclés de blanc.
pub const EUROPE: Color = rgb(0x003399);
pub const AMI_FOND: Color = rgb(0x22344a);
pub const ZOMBIE: Color = rgb(0xc4402e);
pub const CHASSE: Color = rgb(0xff6a3f);
pub const CUIVRE: Color = rgb(0xcf8a5b);
pub const KO: Color = rgb(0xff9a85);

/// Polices de l'interface, depuis la publication d'assets ; DotGothic16 en repli
/// tant qu'elles manquent (publication d'avant).
#[derive(Resource)]
pub struct Polices {
    pub texte: Handle<Font>,
    pub titre: Handle<Font>,
}

/// Style d'un texte de l'interface : police et taille (px).
#[derive(Component, Clone, Copy, PartialEq)]
pub enum Style {
    Texte(f32),
    Titre(f32),
}

/// Police d'un style : celle de la charte si chargée, sinon le repli.
pub fn police(
    style: Style,
    polices: Option<&Polices>,
    prete: impl Fn(&Handle<Font>) -> bool,
    repli: &Handle<Font>,
) -> TextFont {
    let (h, taille) = match (style, polices) {
        (Style::Texte(t), Some(p)) if prete(&p.texte) => (p.texte.clone(), t),
        (Style::Titre(t), Some(p)) if prete(&p.titre) => (p.titre.clone(), t),
        // DotGothic16 : 16 px, sa taille native, quel que soit le style.
        _ => (repli.clone(), 16.0),
    };
    let mut f = TextFont::from_font_size(FontSize::Px(taille)).with_font(h);
    f.font_smoothing = FontSmoothing::None;
    f
}

/// Texte de l'interface.
pub fn texte(t: impl Into<String>, taille: f32, couleur: Color) -> impl Bundle {
    (Text::new(t), Style::Texte(taille), TextColor(couleur))
}

/// Titre (Jersey 10), en capitales.
pub fn titre(t: &str, taille: f32) -> impl Bundle {
    (Text::new(t.to_uppercase()), Style::Titre(taille), TextColor(PAPIER))
}

/// Cartouche, filet extérieur : `node` porte la position et la taille.
pub fn cartouche(mut node: Node) -> impl Bundle {
    node.border = UiRect::all(px(1));
    node.padding = UiRect::all(px(3));
    (node, BackgroundColor(PANNEAU), BorderColor::all(TRAIT_CLAIR))
}

/// Cartouche, filet intérieur, qui contient le panneau.
pub fn interieur(padding: UiRect, direction: FlexDirection, gap: f32) -> impl Bundle {
    (
        Node {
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

/// Touche de clavier : « T », « F1 », « clic dr. ».
pub fn touche(t: &str) -> impl Bundle {
    (
        Node { padding: UiRect::axes(px(4), px(0)), ..default() },
        BackgroundColor(TOUCHE),
        children![(Text::new(t), Style::Texte(16.0), TextColor(ENCRE))],
    )
}
