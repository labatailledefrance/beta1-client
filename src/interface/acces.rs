//! Accessibilité appliquée à l'interface et aux couches (C-08) : échelle de l'interface
//! (`UiScale` de Bevy), repeinte des couches quand les couleurs pour daltoniens changent,
//! et contraste élevé : fonds opaques, gris éclaircis, filets plus clairs, étiquettes de la
//! carte sur fond uni, contour des icônes. Les nœuds gardent leurs couleurs d'origine, rendues
//! quand le contraste élevé cesse : comme un filtre posé sur l'affichage, qui ne change pas ce
//! que les autres systèmes écrivent. Les réglages sont dans [`crate::accessibilite`].

use bevy::prelude::*;

use super::charte::*;
use crate::accessibilite::Accessibilite;
use crate::app::StateRes;
use crate::icones::Icone;

/// Texte posé sur la carte, le monde ou la scène du menu (lieu, commune, état du serveur) :
/// sur fond uni en contraste élevé. Il porte un `BackgroundColor`, transparent sinon.
#[derive(Component)]
pub struct EtiquetteCarte;

/// Nœud que le contraste élevé laisse tel quel (cadre de sélection : le monde se voit au travers).
#[derive(Component)]
pub struct SansContraste;

/// Couleurs d'origine d'un nœud repeint par le contraste élevé.
#[derive(Component)]
pub(crate) struct FondOrigine(Color);
#[derive(Component)]
pub(crate) struct TexteOrigine(Color);
#[derive(Component)]
pub(crate) struct TraitOrigine(BorderColor);
/// Contour posé sur une icône par le contraste élevé.
#[derive(Component)]
pub(crate) struct ContourAjoute;

/// Fond d'une étiquette de la carte en contraste élevé.
const FOND_ETIQUETTE: Color = ENCRE;

/// Applique les réglages quand ils changent : publiés pour la logique pure et les tâches de
/// fond ; couleurs pour daltoniens changées : les couches peintes (vue contrôle, densités,
/// population) sont repeintes. L'échelle de l'interface suit aussi la taille de la fenêtre.
pub fn appliquer(
    acces: Res<Accessibilite>,
    mut echelle: ResMut<UiScale>,
    fenetres: Query<&Window, With<bevy::window::PrimaryWindow>>,
    state: Option<ResMut<StateRes>>,
    mut avant: Local<Option<Accessibilite>>,
) {
    let fenetre = fenetres.single().map_or((1920.0, 1080.0), |f| (f.width(), f.height()));
    let f = crate::accessibilite::echelle_effective(acces.facteur_interface(), fenetre);
    if echelle.0 != f {
        echelle.0 = f;
        crate::accessibilite::publier_echelle(f);
    }
    if !acces.is_changed() {
        return;
    }
    crate::accessibilite::publier(&acces);
    if avant.is_some_and(|a| a.daltonisme != acces.daltonisme)
        && let Some(mut s) = state
    {
        s.0.version_communes += 1;
        s.0.version_densites += 1;
        s.0.version_comptes += 1;
    }
    *avant = Some(*acces);
}

/// Nœud qui couvre tout l'écran.
fn voile(n: &Node) -> bool {
    n.width == Val::Percent(100.0) && n.height == Val::Percent(100.0)
}

/// Fond voulu en contraste élevé : une étiquette de la carte prend un fond uni.
fn fond_voulu(c: Color, etiquette: bool) -> Color {
    if etiquette && c.alpha() < 0.05 { FOND_ETIQUETTE } else { fond_contraste(c) }
}

fn bord_voulu(b: &BorderColor) -> BorderColor {
    BorderColor {
        top: trait_contraste(b.top),
        right: trait_contraste(b.right),
        bottom: trait_contraste(b.bottom),
        left: trait_contraste(b.left),
    }
}

/// Contraste élevé : repeint les nœuds apparus ou changés (tous, quand le réglage change), et
/// rend leurs couleurs d'origine quand il cesse.
#[allow(clippy::type_complexity)]
pub fn contraster(
    mut commands: Commands,
    acces: Res<Accessibilite>,
    mut fonds: Query<
        (Entity, &mut BackgroundColor, Option<&FondOrigine>, Has<EtiquetteCarte>, &Node),
        Without<SansContraste>,
    >,
    mut textes: Query<(Entity, &mut TextColor, Option<&TexteOrigine>)>,
    mut traits: Query<(Entity, &mut BorderColor, Option<&TraitOrigine>), Without<SansContraste>>,
    icones: Query<(Entity, Has<ContourAjoute>), With<Icone>>,
    mut fait: Local<bool>,
) {
    let tous = acces.is_changed() || !*fait;
    *fait = true;
    let on = acces.contraste;
    if !on && !tous {
        return;
    }
    for (e, mut c, o, etiquette, n) in &mut fonds {
        if !tous && !c.is_changed() {
            continue;
        }
        // Voile plein écran (sous le menu principal, sous les options) : il reste un voile, le
        // fond de la scène se voit encore ; les panneaux posés dessus sont opaques.
        if voile(n) && o.is_none() {
            continue;
        }
        match (on, o) {
            (true, Some(FondOrigine(x))) if c.0 == fond_voulu(*x, etiquette) => {}
            (true, _) => {
                let source = c.0;
                let voulu = fond_voulu(source, etiquette);
                if voulu != source {
                    commands.entity(e).insert(FondOrigine(source));
                    c.0 = voulu;
                } else if o.is_some() {
                    commands.entity(e).remove::<FondOrigine>();
                }
            }
            (false, Some(FondOrigine(x))) => {
                if c.0 == fond_voulu(*x, etiquette) {
                    c.0 = *x;
                }
                commands.entity(e).remove::<FondOrigine>();
            }
            (false, None) => {}
        }
    }
    for (e, mut c, o) in &mut textes {
        if !tous && !c.is_changed() {
            continue;
        }
        match (on, o) {
            (true, Some(TexteOrigine(x))) if c.0 == texte_contraste(*x) => {}
            (true, _) => {
                let source = c.0;
                let voulu = texte_contraste(source);
                if voulu != source {
                    commands.entity(e).insert(TexteOrigine(source));
                    c.0 = voulu;
                } else if o.is_some() {
                    commands.entity(e).remove::<TexteOrigine>();
                }
            }
            (false, Some(TexteOrigine(x))) => {
                if c.0 == texte_contraste(*x) {
                    c.0 = *x;
                }
                commands.entity(e).remove::<TexteOrigine>();
            }
            (false, None) => {}
        }
    }
    for (e, mut b, o) in &mut traits {
        if !tous && !b.is_changed() {
            continue;
        }
        match (on, o) {
            (true, Some(TraitOrigine(x))) if *b == bord_voulu(x) => {}
            (true, _) => {
                let source = *b;
                let voulu = bord_voulu(&source);
                if voulu != source {
                    commands.entity(e).insert(TraitOrigine(source));
                    *b = voulu;
                } else if o.is_some() {
                    commands.entity(e).remove::<TraitOrigine>();
                }
            }
            (false, Some(TraitOrigine(x))) => {
                if *b == bord_voulu(x) {
                    *b = *x;
                }
                commands.entity(e).remove::<TraitOrigine>();
            }
            (false, None) => {}
        }
    }
    // Icônes : un contour clair, hors de leur place (il ne pousse rien).
    for (e, contour) in &icones {
        match (on, contour) {
            (true, false) => {
                commands.entity(e).insert((Outline::new(px(1), px(1), PAPIER), ContourAjoute));
            }
            (false, true) => {
                commands.entity(e).remove::<(Outline, ContourAjoute)>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn couleurs_du_contraste() {
        assert_eq!(fond_contraste(PANNEAU).alpha(), 1.0, "panneaux opaques");
        assert_eq!(fond_contraste(Color::NONE), Color::NONE, "l'invisible le reste");
        assert_eq!(fond_voulu(Color::NONE, true), FOND_ETIQUETTE, "étiquette sur fond uni");
        assert_eq!(texte_contraste(DOUX), DOUX_CONTRASTE);
        assert_eq!(texte_contraste(PAPIER), PAPIER);
        assert_eq!(trait_contraste(TRAIT), TRAIT_CONTRASTE);
    }
}
