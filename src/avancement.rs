//! Barres de progression des actions en cours (D-04), au-dessus de ceux qui les font, sans rien
//! choisir : chargement, plein, munitions, mise en batterie, tir, soins, corps ramassés ou
//! brûlés, largage, navettes (le serveur en envoie la part faite, `Actions`), centrales qui
//! redémarrent (G-04), usines et raffineries qui produisent (A-09), et constructions :
//! chantiers, réparations, démontages, barre de vie de celles qui sont endommagées. Le bouton
//! « Avancement » ([`crate::calques`]) les éteint.
//!
//! Plusieurs barres d'une même action au même endroit de l'écran n'en font qu'une, à leur
//! moyenne : « Chargement ×4 · 45 % ».

use bevy::prelude::*;

use beta1_common::catalogue::IdConstruction;
use beta1_common::communes::Communes;
use beta1_common::geo::Pos;
use beta1_common::protocol::{BATIE, EtatProduction};

use crate::actions::{BarresPlacees, nom, nom_aeronef};
use crate::app::{CameraPrincipale, Extrapolees, GlobeRes, VueRes, sol};
use crate::carte_lieux::CarteLieux;
use crate::charte::{AMI, PANNEAU, PAPIER, Style, TRAIT_CLAIR};
use crate::constructions::{EN_TRAVAUX, barre};
use crate::options::elements::Element;
use crate::state::{ClientState, StateRes};

/// Barres à l'écran au plus.
const BARRES: usize = 48;
/// Au-delà de ce nombre, les barres sont sans texte.
const AVEC_TEXTE: usize = 20;
/// Largeur d'une barre (px d'interface).
const LARGEUR: f32 = 96.0;
/// Hauteur d'une barre et de son texte (px d'interface) : deux barres d'une même action plus
/// proches que cela se confondent, deux actions différentes s'écartent.
const HAUTEUR: f32 = 34.0;
/// Largeur d'un caractère du texte (px d'interface).
const CARACTERE: f32 = 7.5;
/// Au-delà de cette distance (m), seuls les chantiers commencés ont une barre.
const CHANTIERS_JUSQU_A: f32 = 900.0;

/// Une barre à l'écran : où (px d'interface, son bas au milieu), quoi, la part faite (0 à 100),
/// l'état (un chantier qui attend) et combien d'actions elle réunit.
#[derive(Debug, Clone, PartialEq)]
struct Barre {
    place: Vec2,
    nom: &'static str,
    part: f32,
    etat: Option<&'static str>,
    nombre: usize,
}

impl Barre {
    fn texte(&self) -> String {
        let n = if self.nombre > 1 { format!(" ×{}", self.nombre) } else { String::new() };
        let etat = self.etat.map_or(String::new(), |e| format!(" · {e}"));
        format!("{}{n} · {} %{etat}", self.nom, self.part.floor())
    }

    /// Largeur de la barre et de son texte (px d'interface).
    fn largeur(&self) -> f32 {
        (self.texte().chars().count() as f32 * CARACTERE).max(LARGEUR)
    }

    /// Ce qu'elle prend à l'écran, son texte compris (px d'interface).
    fn cadre(&self) -> Rect {
        let demi = self.largeur() / 2.0;
        Rect::from_corners(self.place - Vec2::new(demi, HAUTEUR), self.place + Vec2::X * demi)
    }

    /// Les deux se couvriraient à l'écran.
    fn couvre(&self, autre: &Barre) -> bool {
        (self.place.x - autre.place.x).abs() < (self.largeur() + autre.largeur()) / 2.0
            && (self.place.y - autre.place.y).abs() < HAUTEUR
    }

    /// Réunit une autre action du même nom : la moyenne ; un seul chantier en travaux, et le
    /// groupe avance.
    fn absorber(&mut self, autre: &Barre) {
        self.part = (self.part * self.nombre as f32 + autre.part) / (self.nombre + 1) as f32;
        self.nombre += 1;
        if autre.etat == Some(EN_TRAVAUX) {
            self.etat = autre.etat;
        }
    }
}

/// Réunit les actions de même nom proches à l'écran, puis écarte vers le haut celles qui se
/// couvriraient ; les plus proches de `centre` d'abord, [`BARRES`] au plus.
fn reunir(mut actions: Vec<Barre>, centre: Vec2) -> Vec<Barre> {
    actions.sort_by(|a, b| a.place.distance_squared(centre).total_cmp(&b.place.distance_squared(centre)));
    let mut barres: Vec<Barre> = Vec::new();
    for a in actions {
        if let Some(b) = barres.iter_mut().find(|b| b.nom == a.nom && b.couvre(&a)) {
            b.absorber(&a);
        } else if barres.len() < BARRES {
            barres.push(a);
        }
    }
    for k in 1..barres.len() {
        // Au plus autant d'écarts que de barres : il finit par trouver une place.
        for _ in 0..k {
            match barres[..k].iter().find(|b| b.couvre(&barres[k])).map(|b| b.place.y) {
                Some(y) => barres[k].place.y = y - HAUTEUR,
                None => break,
            }
        }
    }
    barres
}

/// Une action en cours dans le monde.
struct Action {
    pos: Pos,
    /// Hauteur de sa barre au-dessus du sol (m) ; `None` : sous elle, à l'écran.
    hauteur: Option<f32>,
    nom: &'static str,
    part: f32,
    etat: Option<&'static str>,
}

/// Hauteur au-dessus du sol de la barre d'un lieu (m).
const SUR_UN_LIEU: f32 = 20.0;

/// Lots en cours des usines et des raffineries ; rien où la garnison manque.
fn productions<'a>(state: &'a ClientState, lieux: &'a CarteLieux) -> impl Iterator<Item = Action> + 'a {
    let tenus = lieux.productions(state).filter(|(_, v)| v.etat != EtatProduction::SansGarnison);
    tenus.map(|(pos, v)| Action {
        pos,
        hauteur: Some(SUR_UN_LIEU),
        nom: "Production",
        part: crate::production::part(v) * 100.0,
        etat: crate::production::arret(v),
    })
}

/// Actions en cours ; `pres` : les chantiers qui n'ont pas commencé et les constructions
/// endommagées aussi.
fn actions(
    state: &ClientState,
    (communes, lieux): (Option<&Communes>, Option<&CarteLieux>),
    ex: &Extrapolees,
    pres: bool,
) -> Vec<Action> {
    let mut v = Vec::new();
    let redemarrages = communes.into_iter().flat_map(|c| state.energie.redemarrages(c));
    v.extend(redemarrages.map(|(pos, part)| Action {
        pos,
        hauteur: Some(SUR_UN_LIEU),
        nom: "Redémarrage",
        part: part * 100.0,
        etat: None,
    }));
    v.extend(lieux.into_iter().flat_map(|l| productions(state, l)));
    let tours = crate::postes::Tours::de(state);
    for a in &state.actions {
        let n = a.numero;
        let mut libelle = nom(a.genre);
        let ici = if let Some(u) = state.unites.iter().find(|u| u.numero == n) {
            Some((u.pos, if u.vehicule.is_some() { 4.5 } else { tours.hauteur(u.pos) + 2.6 }))
        } else if let Some(x) = state.aeronefs.iter().find(|x| x.numero == n) {
            libelle = nom_aeronef(a.genre, x.perte == 0);
            Some((x.pos, 7.0 + ex.hauteur(n).unwrap_or(f32::from(x.hauteur) / 10.0)))
        } else if let Some(x) = state.trains.iter().find(|x| x.numero == n) {
            Some((x.pos(), 6.0))
        } else {
            state.navires.iter().find(|x| x.numero == n).map(|x| (x.pos, 9.0))
        };
        if let Some((p, h)) = ici {
            let pos = ex.position(n).unwrap_or(p);
            v.push(Action { pos, hauteur: Some(h), nom: libelle, part: f32::from(a.part), etat: None });
        }
    }
    v.extend(state.zones_actives.iter().map(|z| Action {
        pos: z.pos,
        hauteur: Some(4.0),
        nom: nom(z.genre),
        part: f32::from(z.part),
        etat: None,
    }));
    for (t, l) in &state.constructions {
        let montrees = l.iter().filter(|c| pres || (1..BATIE).contains(&c.avancement));
        // Sous la construction : au-dessus, le pictogramme dit ce qui la bloque.
        v.extend(montrees.filter_map(|c| {
            let genre = state.catalogue.as_ref().and_then(|x| x.construction(IdConstruction(c.genre)));
            let (nom, part, etat) = barre(c, genre.is_some_and(|t| t.levage))?;
            Some(Action { pos: Pos { tile: *t, local: c.local }, hauteur: None, nom, part, etat })
        }));
    }
    v
}

#[derive(Component)]
pub(crate) struct NoeudBarre(usize);
#[derive(Component)]
pub(crate) struct Jauge;

/// Une barre, cachée.
fn noeud(rang: usize) -> impl Bundle {
    (
        NoeudBarre(rang),
        Element::Avancement,
        Node {
            position_type: PositionType::Absolute,
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            width: px(LARGEUR * 4.0),
            display: Display::None,
            ..default()
        },
        GlobalZIndex(-3),
        children![
            (
                Text::new(""),
                Style::Texte(17.0),
                TextColor(PAPIER),
                TextShadow { offset: Vec2::splat(1.0), color: Color::BLACK },
            ),
            (
                Node { width: px(LARGEUR), height: px(9), border: UiRect::all(px(1)), ..default() },
                BackgroundColor(PANNEAU),
                BorderColor::all(TRAIT_CLAIR),
                children![
                    (Jauge, Node { width: percent(0), height: percent(100), ..default() }, BackgroundColor(AMI),)
                ],
            ),
        ],
    )
}

/// Place les barres des actions en cours ; il s'en crée quand il en manque, à voir à l'image suivante.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn afficher(
    mut commands: Commands,
    state: Res<StateRes>,
    vue: Res<VueRes>,
    globe: Res<GlobeRes>,
    ex: Res<Extrapolees>,
    terrain: Res<crate::terrain::Terrain>,
    (communes, lieux): (Option<Res<crate::communes::CommunesRes>>, Option<Res<CarteLieux>>),
    calques: Res<crate::calques::Calques>,
    fenetres: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<CameraPrincipale>>,
    mut noeuds: Query<(&NoeudBarre, &mut Node, &Children), Without<Jauge>>,
    mut textes: Query<(&mut Text, &mut Visibility)>,
    enfants: Query<&Children, Without<NoeudBarre>>,
    mut jauges: Query<&mut Node, With<Jauge>>,
    mut placees: MessageWriter<BarresPlacees>,
) {
    let (Some(v), Ok((cam, gt)), Ok(f)) = (&vue.0, cameras.single(), fenetres.single()) else { return };
    let relief = (v.distance(f.height()) <= crate::relief::VISIBLE).then_some(&*terrain);
    let k = crate::accessibilite::echelle_de(Element::Avancement);
    let taille = Vec2::new(f.width(), f.height()) / k;
    let mut barres = Vec::new();
    if calques.montre(crate::calques::Couche::Avancement) && !globe.actif() {
        let carte = (communes.as_ref().and_then(|c| c.lues()), lieux.as_deref());
        for a in actions(&state.0, carte, &ex, v.distance(f.height()) <= CHANTIERS_JUSQU_A) {
            // Sur la carte, sans relief, la hauteur n'a pas de sens : au-dessus de l'icône.
            let (h, marge) = match (a.hauteur, relief.is_some()) {
                (Some(h), true) => (h, -4.0),
                (Some(_), false) => (0.0, -16.0),
                (None, _) => (0.0, HAUTEUR + 8.0),
            };
            let Ok(e) = cam.world_to_viewport(gt, sol(v, relief, a.pos) + Vec3::Z * h) else { continue };
            let place = e / k + Vec2::Y * marge;
            if place.cmpge(Vec2::ZERO).all() && place.cmple(taille).all() {
                barres.push(Barre { place, nom: a.nom, part: a.part, etat: a.etat, nombre: 1 });
            }
        }
    }
    let barres = reunir(barres, taille / 2.0);
    // Aux autres, en px d'interface, à l'échelle générale.
    let f = crate::options::elements::facteur(Element::Avancement);
    let cadres = barres.iter().map(Barre::cadre).map(|c| Rect::from_corners(c.min * f, c.max * f));
    placees.write(BarresPlacees(cadres.collect()));
    let avec_texte = barres.len() <= AVEC_TEXTE;
    for rang in noeuds.iter().count()..barres.len() {
        commands.spawn(noeud(rang));
    }
    for (n, mut noeud, e) in &mut noeuds {
        let Some(b) = barres.get(n.0) else {
            crate::charte::cacher(&mut noeud);
            continue;
        };
        let voulu = (Display::Flex, px(b.place.x - LARGEUR * 2.0), px(taille.y - b.place.y));
        if (noeud.display, noeud.left, noeud.bottom) != voulu {
            (noeud.display, noeud.left, noeud.bottom) = voulu;
        }
        let [texte, cadre] = e[..] else { continue };
        if let Ok((mut t, mut visible)) = textes.get_mut(texte) {
            let voulu = b.texte();
            if t.0 != voulu {
                t.0 = voulu;
            }
            let voulue = if avec_texte { Visibility::Inherited } else { Visibility::Hidden };
            if *visible != voulue {
                *visible = voulue;
            }
        }
        let jauge = enfants.get(cadre).ok().and_then(|c| c.first().copied());
        if let Some(mut j) = jauge.and_then(|j| jauges.get_mut(j).ok()) {
            let voulue = percent(b.part.clamp(0.0, 100.0));
            if j.width != voulue {
                j.width = voulue;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn barre(x: f32, y: f32, nom: &'static str, part: f32) -> Barre {
        Barre { place: Vec2::new(x, y), nom, part, etat: None, nombre: 1 }
    }

    #[test]
    fn les_memes_actions_proches_se_reunissent() {
        let v = vec![
            barre(100.0, 100.0, "Chargement", 20.0),
            barre(130.0, 110.0, "Chargement", 40.0),
            barre(90.0, 95.0, "Chargement", 60.0),
            barre(600.0, 100.0, "Chargement", 10.0),
        ];
        let r = reunir(v, Vec2::new(100.0, 100.0));
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].nombre, r[0].part), (3, 40.0));
        assert_eq!(r[0].texte(), "Chargement ×3 · 40 %");
        assert_eq!(r[1].texte(), "Chargement · 10 %");
    }

    #[test]
    fn les_actions_differentes_ne_se_couvrent_pas() {
        let noms = ["Chargement", "Carburant", "Munitions", "Chantier", "Largage"];
        let v = noms.iter().enumerate().map(|(k, n)| barre(100.0 + k as f32, 300.0, n, 50.0)).collect();
        let r = reunir(v, Vec2::ZERO);
        assert_eq!(r.len(), 5);
        for (i, a) in r.iter().enumerate() {
            for b in &r[..i] {
                assert!(!a.couvre(b) && a.place.y != b.place.y, "{r:?}");
            }
        }
    }

    #[test]
    fn une_ligne_de_chantiers_n_a_qu_une_barre() {
        let chantier =
            |k: usize, part, etat| Barre { etat: Some(etat), ..barre(20.0 * k as f32, 0.0, "Chantier", part) };
        let mut v: Vec<Barre> = (0..7).map(|k| chantier(k, 0.0, "attend les bâtisseurs")).collect();
        v.push(chantier(7, 40.0, EN_TRAVAUX));
        let r = reunir(v, Vec2::ZERO);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].texte(), "Chantier ×8 · 5 % · en travaux");
    }

    #[test]
    fn une_barre_n_affiche_cent_que_finie() {
        assert_eq!(barre(0.0, 0.0, "Chantier", 99.9).texte(), "Chantier · 99 %");
    }

    #[test]
    fn le_cadre_d_une_barre_contient_son_texte() {
        // « Emballage · 5 % » : 15 caractères, plus larges que la barre ; son bas est à sa place.
        assert_eq!(barre(200.0, 300.0, "Emballage", 5.0).cadre(), Rect::new(143.75, 266.0, 256.25, 300.0));
        // Un texte court : la largeur de la barre.
        assert_eq!(barre(200.0, 300.0, "Tir", 5.0).cadre().width(), LARGEUR);
    }
}
