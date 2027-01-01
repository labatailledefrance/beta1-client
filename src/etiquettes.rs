//! Étiquettes au-dessus des toits : ce que la vue 3D dit d'un bâtiment sans qu'on y clique. Des bâtiments proches à
//! l'écran n'en ont qu'une, à leur total. Chaque domaine a les siennes ([`crate::colons`], [`crate::occupes`]), les ports aussi ([`crate::ports`]).

use std::collections::BTreeMap;
use std::ops::AddAssign;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use beta1_common::geo::{Pos, TileId};

use crate::app::{CameraPrincipale, GlobeRes, VueRes, sol};
use crate::charte::{PANNEAU, PAPIER, Style, cacher, placer};
use crate::options::elements::Element;
use crate::positions::Planche;
use crate::terrain::Terrain;
use crate::vue::Vue;

/// Étiquettes d'une sorte à l'écran, au plus.
pub const ETIQUETTES: usize = 32;
/// Toits plus proches que cela à l'écran (px des étiquettes) : une seule étiquette.
const ECART: Vec2 = Vec2::new(110.0, 30.0);
/// Au-delà de cette distance de l'œil (m), pas d'étiquette : la vue contrôle compte par commune.
const PORTEE: f32 = 3_000.0;
/// Au-dessus du toit (m).
const AU_DESSUS: f32 = 2.0;

/// Un toit : son point au sol, sa hauteur (m), et ce qu'on en dit.
pub type Toit<T> = (Pos, f32, T);
/// Une étiquette : sa place à l'écran (px des étiquettes), et ce qu'elle dit.
pub type Etiquette<T> = (Vec2, T);
/// Ce qu'on dit des bâtiments de chaque tile, identifiants croissants.
pub type Valeurs<T> = BTreeMap<TileId, Vec<(u64, T)>>;

/// Une sorte d'étiquettes.
pub trait SorteEtiquettes: Default + Send + Sync + 'static {
    /// Sous le point visé, et non au-dessus.
    const DESSOUS: bool;
}

/// Une étiquette de la sorte `S`, par son rang.
#[derive(Component)]
pub struct Noeud<S: SorteEtiquettes>(pub S, pub usize);

/// Ce qui s'écrit des étiquettes d'une sorte.
type Ecrits<'w, 's, S> =
    Query<'w, 's, (&'static Noeud<S>, &'static mut Node, &'static mut Text, &'static mut TextColor)>;

/// Les étiquettes d'une sorte : il s'en crée quand il en manque, à voir à l'image suivante, puis elles se gardent.
/// Toutes prêtes d'avance, elles coûteraient à chaque image : Bevy parcourt aussi les éléments cachés.
#[derive(SystemParam)]
pub struct Noeuds<'w, 's, S: SorteEtiquettes> {
    commands: Commands<'w, 's>,
    ecrits: Ecrits<'w, 's, S>,
}

/// Une étiquette de la sorte `S`, cachée.
fn noeud<S: SorteEtiquettes>(rang: usize) -> impl Bundle {
    (
        Noeud(S::default(), rang),
        Element::Etiquettes,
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
        UiTransform::from_translation(Val2::percent(-50.0, if S::DESSOUS { 0.0 } else { -100.0 })),
        GlobalZIndex(-3),
    )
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

    /// Où se dessine ce lieu, sur le relief, la carte ou le globe ; `None` : loin de la vue, ou de l'autre côté du globe.
    pub fn point(&self, p: Pos) -> Option<Vec3> {
        let (v, f) = (self.vue.0.as_ref()?, self.fenetres.single().ok()?);
        if self.de_pres(crate::relief::VISIBLE).is_some() {
            return (p.tile.zone() == v.zone()).then(|| sol(v, Some(&*self.terrain), p));
        }
        let oeil = self.cameras.single().ok()?.1.translation();
        Planche::new(v, &self.globe, oeil).pos(p, f.width().max(f.height()) * v.echelle * 2.0)
    }

    /// Où ce point du rendu se voit à l'écran (px de l'élément `e`, étiquettes ou bulles).
    pub fn place(&self, p: Vec3, e: Element) -> Option<Vec2> {
        let (cam, gt) = self.cameras.single().ok()?;
        Some(cam.world_to_viewport(gt, p).ok()? / crate::accessibilite::echelle_de(e))
    }

    /// Le curseur (px de l'élément `e`).
    pub fn curseur(&self, e: Element) -> Option<Vec2> {
        Some(self.fenetres.single().ok()?.cursor_position()? / crate::accessibilite::echelle_de(e))
    }

    /// Taille de l'écran (px de l'élément `e`).
    pub fn taille(&self, e: Element) -> Option<Vec2> {
        let f = self.fenetres.single().ok()?;
        Some(Vec2::new(f.width(), f.height()) / crate::accessibilite::echelle_de(e))
    }

    /// Étiquettes de ces toits ; aucune sur le globe, ni de trop loin ; `None` : rien n'est encore dessiné.
    pub fn etiquettes<T: Copy + AddAssign>(&self, toits: &[Toit<T>]) -> Option<Vec<Etiquette<T>>> {
        let (Some(_), Ok(_), Some(taille)) = (&self.vue.0, self.cameras.single(), self.taille(Element::Etiquettes))
        else {
            return None;
        };
        let Some(v) = self.de_pres(PORTEE) else { return Some(Vec::new()) };
        let ici = toits.iter().filter(|(p, ..)| p.tile.zone() == v.zone());
        let places = ici.filter_map(|&(p, hauteur, x)| {
            let toit = sol(v, Some(&*self.terrain), p) + Vec3::Z * (hauteur + AU_DESSUS);
            let place = self.place(toit, Element::Etiquettes)?;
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

impl<S: SorteEtiquettes> Noeuds<'_, '_, S> {
    /// Pose ces étiquettes, et cache celles qui ne servent pas ; `dire` : leur texte et sa couleur.
    pub fn poser<T>(&mut self, etiquettes: &[Etiquette<T>], dire: impl Fn(&T) -> (String, Color)) {
        for rang in self.ecrits.iter().count()..etiquettes.len() {
            self.commands.spawn(noeud::<S>(rang));
        }
        for (rang, mut noeud, mut texte, mut couleur) in &mut self.ecrits {
            let Some((place, x)) = etiquettes.get(rang.1) else {
                cacher(&mut noeud);
                continue;
            };
            placer(&mut noeud, *place);
            let (voulu, teinte) = dire(x);
            if texte.0 != voulu {
                texte.0 = voulu;
            }
            couleur.set_if_neq(TextColor(teinte));
        }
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

    /// Des étiquettes pour l'essai, et celles qu'on veut montrer.
    #[derive(Default)]
    struct Essai;
    impl SorteEtiquettes for Essai {
        const DESSOUS: bool = false;
    }
    #[derive(Resource)]
    struct Voulues(Vec<Etiquette<u32>>);

    #[test]
    fn les_etiquettes_se_creent_au_besoin() {
        let mut app = App::new();
        app.insert_resource(Voulues(Vec::new()));
        app.add_systems(Update, |v: Res<Voulues>, mut n: Noeuds<Essai>| n.poser(&v.0, |x| (x.to_string(), PAPIER)));
        // Celles qui existent, puis les textes de celles qui se voient.
        let mut vues = |voulues: &[u32]| {
            app.world_mut().resource_mut::<Voulues>().0 = voulues.iter().map(|x| (Vec2::splat(9.0), *x)).collect();
            app.update();
            app.update();
            let monde = app.world_mut();
            let mut q = monde.query_filtered::<(&Node, &Text), With<Noeud<Essai>>>();
            let mut textes: Vec<String> =
                q.iter(monde).filter(|(n, _)| n.display != Display::None).map(|(_, t)| t.0.clone()).collect();
            textes.sort();
            (q.iter(monde).count(), textes)
        };
        assert_eq!(vues(&[]), (0, vec![]), "rien à montrer, rien de créé");
        assert_eq!(vues(&[4, 5, 6]), (3, vec!["4".to_owned(), "5".to_owned(), "6".to_owned()]));
        assert_eq!(vues(&[7]), (3, vec!["7".to_owned()]), "gardées, cachées");
        assert_eq!(vues(&[7, 8]), (3, vec!["7".to_owned(), "8".to_owned()]));
    }
}
