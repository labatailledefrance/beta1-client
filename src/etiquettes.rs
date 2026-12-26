//! Étiquettes au-dessus des toits : ce que la vue 3D dit d'un bâtiment sans qu'on y clique. Des bâtiments proches à
//! l'écran n'en ont qu'une, à leur total. Chaque domaine a les siennes ([`crate::colons`], [`crate::occupes`]), les ports aussi ([`crate::ports`]).

use std::collections::BTreeMap;
use std::ops::AddAssign;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use beta1_common::geo::{Pos, TileId};

use crate::app::{CameraPrincipale, GlobeRes, VueRes, sol};
use crate::charte::{PANNEAU, PAPIER, Style};
use crate::terrain::Terrain;
use crate::vue::Vue;

/// Étiquettes d'une sorte à l'écran, au plus.
pub const ETIQUETTES: usize = 32;
/// Toits plus proches que cela à l'écran (px d'interface) : une seule étiquette.
const ECART: Vec2 = Vec2::new(110.0, 30.0);
/// Au-delà de cette distance de l'œil (m), pas d'étiquette : la vue contrôle compte par commune.
const PORTEE: f32 = 3_000.0;
/// Au-dessus du toit (m).
const AU_DESSUS: f32 = 2.0;

/// Un toit : son point au sol, sa hauteur (m), et ce qu'on en dit.
pub type Toit<T> = (Pos, f32, T);
/// Une étiquette : sa place à l'écran (px d'interface), et ce qu'elle dit.
pub type Etiquette<T> = (Vec2, T);
/// Ce qu'on dit des bâtiments de chaque tile, identifiants croissants.
pub type Valeurs<T> = BTreeMap<TileId, Vec<(u64, T)>>;

/// Les étiquettes d'une sorte `S`, par leur rang.
#[derive(Component)]
pub struct Noeud<S: Send + Sync + 'static>(pub S, pub usize);

/// Les étiquettes d'une sorte, et ce qui s'en écrit.
pub type Noeuds<'w, 's, S> =
    Query<'w, 's, (&'static Noeud<S>, &'static mut Node, &'static mut Text, &'static mut TextColor)>;

/// Crée les étiquettes de la sorte `S`, cachées ; `dessous` : sous le point visé, et non au-dessus.
pub fn preparer<S: Default + Send + Sync + 'static>(commands: &mut Commands, dessous: bool) {
    for k in 0..ETIQUETTES {
        commands.spawn((
            Noeud(S::default(), k),
            Text::new(""),
            Style::Texte(16.0),
            TextColor(PAPIER),
            BackgroundColor(PANNEAU),
            Node {
                position_type: PositionType::Absolute,
                padding: UiRect::horizontal(px(4)),
                display: Display::None,
                ..default()
            },
            UiTransform::from_translation(Val2::percent(-50.0, if dessous { 0.0 } else { -100.0 })),
            GlobalZIndex(-3),
        ));
    }
}

/// Toits dont le bâtiment est chargé, gardés d'une image à l'autre : refaits quand la version de ce qu'on en dit change, ou
/// quand des tiles se chargent.
#[derive(Default)]
pub struct Toits<V, T> {
    cle: Option<(V, usize)>,
    liste: Vec<Toit<T>>,
}

impl<V: PartialEq, T: Copy> Toits<V, T> {
    /// Les toits des bâtiments de `valeurs`, à leur `version`.
    pub fn a_jour(&mut self, version: V, valeurs: &Valeurs<T>, terrain: &Terrain) -> &[Toit<T>] {
        let cle = Some((version, valeurs.keys().filter(|t| terrain.bati_charge(**t)).count()));
        if self.cle != cle {
            self.cle = cle;
            self.liste = valeurs.iter().flat_map(|(t, l)| terrain.toits(*t, l)).collect();
        }
        &self.liste
    }
}

/// D'où l'on voit les toits.
#[derive(SystemParam)]
pub struct Regard<'w, 's> {
    vue: Res<'w, VueRes>,
    globe: Res<'w, GlobeRes>,
    pub terrain: Res<'w, Terrain>,
    fenetres: Query<'w, 's, &'static Window>,
    cameras: Query<'w, 's, (&'static Camera, &'static GlobalTransform), With<CameraPrincipale>>,
}

impl Regard<'_, '_> {
    /// La vue, si l'œil est à moins de `portee` m du point visé ; `None` : on est plus loin, ou sur le globe.
    pub fn de_pres(&self, portee: f32) -> Option<&Vue> {
        let (v, f) = (self.vue.0.as_ref()?, self.fenetres.single().ok()?);
        (!self.globe.actif() && v.distance(f.height()) <= portee).then_some(v)
    }

    /// Où ce point du rendu se voit à l'écran (px d'interface).
    pub fn place(&self, p: Vec3) -> Option<Vec2> {
        let (cam, gt) = self.cameras.single().ok()?;
        Some(cam.world_to_viewport(gt, p).ok()? / crate::accessibilite::echelle_ui())
    }

    /// Le curseur (px d'interface).
    pub fn curseur(&self) -> Option<Vec2> {
        Some(self.fenetres.single().ok()?.cursor_position()? / crate::accessibilite::echelle_ui())
    }

    /// Taille de l'écran (px d'interface).
    pub fn taille(&self) -> Option<Vec2> {
        let f = self.fenetres.single().ok()?;
        Some(Vec2::new(f.width(), f.height()) / crate::accessibilite::echelle_ui())
    }

    /// Étiquettes de ces toits ; aucune sur le globe, ni de trop loin ; `None` : rien n'est encore dessiné.
    pub fn etiquettes<T: Copy + AddAssign>(&self, toits: &[Toit<T>]) -> Option<Vec<Etiquette<T>>> {
        let (Some(_), Ok(_), Some(taille)) = (&self.vue.0, self.cameras.single(), self.taille()) else {
            return None;
        };
        let Some(v) = self.de_pres(PORTEE) else { return Some(Vec::new()) };
        let ici = toits.iter().filter(|(p, ..)| p.tile.zone() == v.zone());
        let places = ici.filter_map(|&(p, hauteur, x)| {
            let toit = sol(v, Some(&*self.terrain), p) + Vec3::Z * (hauteur + AU_DESSUS);
            let place = self.place(toit)?;
            (place.cmpge(Vec2::ZERO).all() && place.cmple(taille).all()).then_some((place, x))
        });
        Some(reunir(places.collect(), taille / 2.0))
    }
}

/// Réunit les toits plus proches que [`ECART`] à l'écran : l'étiquette reste au premier, le plus près du centre ;
/// [`ETIQUETTES`] au plus, et ce qu'on dit des toits réunis ajouté.
fn reunir<T: AddAssign>(mut toits: Vec<Etiquette<T>>, centre: Vec2) -> Vec<Etiquette<T>> {
    toits.sort_by(|a, b| a.0.distance_squared(centre).total_cmp(&b.0.distance_squared(centre)));
    let mut v: Vec<Etiquette<T>> = Vec::new();
    for (place, x) in toits {
        match v.iter().position(|e| (e.0 - place).abs().cmplt(ECART).all()) {
            Some(k) => v[k].1 += x,
            None if v.len() < ETIQUETTES => v.push((place, x)),
            None => {}
        }
    }
    v
}

/// Pose les étiquettes de la sorte `S`, et cache celles qui ne servent pas ; `dire` : leur texte et sa couleur.
pub fn poser<S: Send + Sync + 'static, T>(
    noeuds: &mut Noeuds<S>,
    etiquettes: &[Etiquette<T>],
    dire: impl Fn(&T) -> (String, Color),
) {
    for (rang, mut noeud, mut texte, mut couleur) in noeuds {
        let Some((place, x)) = etiquettes.get(rang.1) else {
            if noeud.display != Display::None {
                noeud.display = Display::None;
            }
            continue;
        };
        (noeud.display, noeud.left, noeud.top) = (Display::Flex, px(place.x), px(place.y));
        let (voulu, teinte) = dire(x);
        if texte.0 != voulu {
            texte.0 = voulu;
        }
        couleur.set_if_neq(TextColor(teinte));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_toits_proches_a_l_ecran_se_reunissent() {
        let v = vec![
            (Vec2::new(100.0, 100.0), 5),
            (Vec2::new(150.0, 110.0), 4),
            (Vec2::new(150.0, 200.0), 3),
            (Vec2::new(500.0, 100.0), 1),
        ];
        let r = reunir(v, Vec2::new(100.0, 100.0));
        assert_eq!(r, [(Vec2::new(100.0, 100.0), 9), (Vec2::new(150.0, 200.0), 3), (Vec2::new(500.0, 100.0), 1)]);
        let beaucoup = (0..200).map(|k| (Vec2::new(k as f32 * 200.0, 0.0), 1)).collect();
        assert_eq!(reunir(beaucoup, Vec2::ZERO).len(), ETIQUETTES);
    }
}
