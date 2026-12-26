//! Colons (A-15) : les ordres d'aller en chercher et de les installer, et ce qu'on voit d'eux.
//!
//! Un navire qui a des colons à bord les installe d'un clic : un clic droit à terre, dans une commune, ou le
//! bouton « Installer » de sa fiche, d'aussi loin qu'on regarde. Le serveur choisit le port et les logements. S'il lui
//! reste de la place, un clic droit à terre outre-mer l'envoie en embarquer ; vide, le bouton de sa fiche en fait
//! une navette : il va en chercher, revient les installer là où l'on a cliqué, et recommence. Jamais par un simple clic
//! droit en métropole : c'est un voyage de plusieurs semaines.
//!
//! Au-dessus des logements habités, leur nombre : des logements proches à l'écran n'ont qu'une étiquette, à
//! leur total. La couche « Colons » ([`crate::calques`]) les éteint.

use std::collections::BTreeMap;

use bevy::prelude::*;

use beta1_common::catalogue::Catalogue;
use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{Consigne, EtapeConvoi, Hygiene, NavireVue};

use crate::app::StateRes;
use crate::calques::{Calques, Couche};
use crate::charte::PAPIER;
use crate::etiquettes::{Noeuds, Regard, Toits, poser, preparer};
use crate::ordres::{Ordres, detourner};

/// Colons présents dans les logements d'une tile : (bâtiment, colons), bâtiments croissants.
pub type Logements = Vec<(u64, u32)>;

/// Un nombre de colons, en mots.
pub fn en_mots(n: u32) -> String {
    format!("{} colon{}", crate::nombres::milliers(u64::from(n)), if n > 1 { "s" } else { "" })
}

/// Ce qui rend malade dans une colonie, corps et froid à part (A-17), en mots, du pire au moindre ; vide : rien.
pub fn causes(h: Hygiene) -> String {
    let toutes =
        [(h.eau_douteuse, "eau non potable"), (h.entasses, "logements trop pleins"), (h.eaux_usees, "eaux usées")];
    toutes.into_iter().filter(|x| x.0).map(|x| x.1).collect::<Vec<_>>().join(", ")
}

/// Colons présents dans le bâtiment `b` (sa tile, son identifiant).
pub fn presents(habitants: &BTreeMap<TileId, Logements>, (tile, b): (TileId, u64)) -> u32 {
    let l = habitants.get(&tile);
    l.and_then(|l| l.binary_search_by_key(&b, |x| x.0).ok().map(|k| l[k].1)).unwrap_or(0)
}

/// Colons des navires choisis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DesChoisis {
    /// Combien ils en ont à bord, en tout.
    pub nombre: u32,
    /// L'un d'eux peut en prendre d'autres.
    pub places: bool,
}

impl DesChoisis {
    /// Le bouton de leur ordre ; `None` : ils n'en ont pas, et n'en prennent pas.
    pub fn bouton(self) -> Option<&'static str> {
        match self {
            DesChoisis { nombre: 1.., .. } => Some("Installer"),
            DesChoisis { places: true, .. } => Some("Chercher des colons"),
            _ => None,
        }
    }

    /// Ce que ce bouton demande de faire.
    pub fn invite(self) -> &'static str {
        match self.nombre {
            0 => {
                "Chercher des colons : cliquez à terre en métropole, là où les installer à chaque retour, ou outre-mer, là \
                 où en embarquer une fois (Échap : annuler)"
            }
            _ => "Installer les colons : cliquez à terre, là où les loger (Échap : annuler)",
        }
    }
}

/// Le navire `n` peut prendre d'autres colons : le serveur en juge, avec les soldats à bord.
fn a_de_la_place(c: Option<&Catalogue>, n: &NavireVue) -> bool {
    c.and_then(|c| c.navires().get(usize::from(n.genre))).is_some_and(|t| n.colons < u32::from(t.colons))
}

/// Les colons des `navires` choisis (`choisi`).
pub fn des_choisis(navires: &[NavireVue], c: Option<&Catalogue>, choisi: impl Fn(u32) -> bool) -> DesChoisis {
    let choisis = || navires.iter().filter(|n| choisi(n.numero));
    DesChoisis { nombre: choisis().map(|n| n.colons).sum(), places: choisis().any(|n| a_de_la_place(c, n)) }
}

/// En `p`, on embarque des colons : c'est l'outre-mer. En métropole, on les installe.
pub fn outre_mer(p: Pos) -> bool {
    p.tile.zone() != 0
}

fn consigne(p: Pos) -> Consigne {
    if outre_mer(p) { Consigne::ChercherColons { zone: p } } else { Consigne::Installer { zone: p } }
}

/// Le bouton de leur fiche, puis un clic en `p` : l'ordre des navires choisis (`choisi`) qui peuvent le suivre.
pub fn ordre(
    navires: &[NavireVue],
    c: Option<&Catalogue>,
    choisi: impl Fn(u32) -> bool,
    p: Pos,
) -> (Vec<u32>, Consigne) {
    let peut = |n: &NavireVue| a_de_la_place(c, n) || n.colons > 0 && !outre_mer(p);
    (navires.iter().filter(|n| choisi(n.numero) && peut(n)).map(|n| n.numero).collect(), consigne(p))
}

/// Clic droit en `p` : si le point est à terre (`a_terre`, demandé seulement quand un navire y ferait quelque chose),
/// les navires qui allaient s'y rendre y installent leurs colons ou, outre-mer, y en embarquent.
pub fn diriger(
    ordres: &mut Ordres,
    navires: &[NavireVue],
    c: Option<&Catalogue>,
    p: Pos,
    a_terre: impl FnOnce() -> bool,
) {
    let peut = |n: &NavireVue| if outre_mer(p) { a_de_la_place(c, n) } else { n.colons > 0 };
    let porteur = |n: u32| navires.iter().any(|x| x.numero == n && peut(x));
    detourner(ordres, porteur, || a_terre().then(|| consigne(p)));
}

/// Où en est un navire qui va chercher des colons ou en installer, en mots.
pub fn etape(e: EtapeConvoi) -> &'static str {
    match e {
        EtapeConvoi::Attend => "colons : attend un port",
        EtapeConvoi::VersRefuge => "va chercher des colons",
        EtapeConvoi::Embarque => "embarque des colons",
        EtapeConvoi::VersPort => "va débarquer ses colons",
        EtapeConvoi::Debarque => "débarque ses colons",
        EtapeConvoi::SansLogement => "colons : plus de logement libre",
    }
}

/// Étiquettes des logements habités (jeu seulement).
pub struct ColonsPlugin;

/// La sorte de ces étiquettes.
#[derive(Default)]
struct Colons;

impl Plugin for ColonsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, |mut c: Commands| preparer::<Colons>(&mut c, false))
            .add_systems(Update, etiqueter.after(crate::app::placer_camera));
    }
}

/// Place les étiquettes.
fn etiqueter(
    (state, calques, regard): (Res<StateRes>, Res<Calques>, Regard),
    mut toits: Local<Toits<u64, u32>>,
    mut noeuds: Noeuds<Colons>,
) {
    let toits = toits.a_jour(state.0.version_habitants, &state.0.habitants, &regard.terrain);
    let toits = if calques.montre(Couche::Colons) { toits } else { &[] };
    if let Some(e) = regard.etiquettes(toits) {
        poser(&mut noeuds, &e, |n| (en_mots(*n), PAPIER));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commandement::tests::{BREST, avec_navires, n};
    use beta1_common::geo::ZONE_STRIDE;

    /// Une flotte : un ferry qui a des colons et encore de la place, un engin de débarquement, qui n'en prend pas, un
    /// ferry plein, un ferry vide.
    fn flotte() -> (Catalogue, [NavireVue; 4]) {
        let ferry = |numero, colons| NavireVue { colons, ..n(numero, 1, 0.0) };
        (avec_navires(), [ferry(1, 40), n(2, 0, 300.0), ferry(3, 100), ferry(4, 0)])
    }

    #[test]
    fn un_navire_de_colons_les_installe_a_terre() {
        let (c, navires) = flotte();
        let clic = |p: Pos, terre: bool| {
            let mut o = vec![(vec![1, 2, 3, 4], Consigne::Rejoindre { but: p }), (vec![7], Consigne::Tenir)];
            diriger(&mut o, &navires, Some(&c), p, || terre);
            o
        };
        let y_vont = |n: &[u32], p: Pos| (n.to_vec(), Consigne::Rejoindre { but: p });
        let tient = (vec![7], Consigne::Tenir);
        assert_eq!(clic(BREST, false), [y_vont(&[1, 2, 3, 4], BREST), tient.clone()]);
        // Le ferry vide n'en va pas chercher sans qu'on le lui demande.
        let installe = (vec![1, 3], Consigne::Installer { zone: BREST });
        assert_eq!(clic(BREST, true), [y_vont(&[2, 4], BREST), tient.clone(), installe]);
        // Outre-mer, ceux qui ont de la place en embarquent.
        let p = Pos::new(ZONE_STRIDE + 657, 1793, 0.0, 0.0);
        let embarque = (vec![1, 4], Consigne::ChercherColons { zone: p });
        assert_eq!(clic(p, true), [y_vont(&[2, 3], p), tient, embarque]);
    }

    #[test]
    fn le_bouton_de_la_fiche() {
        let (c, navires) = flotte();
        let c = Some(&c);
        let choisis = |qui: &[u32]| des_choisis(&navires, c, |n| qui.contains(&n));
        assert_eq!(choisis(&[1, 2, 3]), DesChoisis { nombre: 140, places: true });
        assert_eq!(
            [&[1, 4][..], &[4], &[2]].map(|q| choisis(q).bouton()),
            [Some("Installer"), Some("Chercher des colons"), None]
        );
        // Vide, il fait la navette, et les installe ici.
        assert_eq!(ordre(&navires, c, |_| true, BREST), (vec![1, 3, 4], Consigne::Installer { zone: BREST }));
        let p = Pos::new(ZONE_STRIDE + 657, 1793, 0.0, 0.0);
        assert_eq!(ordre(&navires, c, |_| true, p), (vec![1, 4], Consigne::ChercherColons { zone: p }));
    }

    #[test]
    fn colons_d_un_batiment_et_en_mots() {
        let t = BREST.normalized().tile;
        let h = BTreeMap::from([(t, vec![(3, 5), (9, 1)])]);
        assert_eq!([(t, 3), (t, 4), (t, 9)].map(|b| presents(&h, b)), [5, 0, 1]);
        assert_eq!([en_mots(1), en_mots(12)], ["1 colon", "12 colons"]);
    }
}
