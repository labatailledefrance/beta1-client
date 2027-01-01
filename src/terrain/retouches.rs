//! Bâtiments retouchés par les mods et le scénario que joue le serveur (B-02, G-06) : la chaîne les ignore, le client
//! les applique en décodant une tile, comme le serveur ([`beta1_common::surcharges`]). Le rang d'un bâtiment, par
//! lequel le serveur en dit les dégâts, est celui de la liste retouchée.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use beta1_common::affichage::monuments::Monument;
use beta1_common::geo::TileId;
use beta1_common::surcharges::Retouches;
use bevy::prelude::*;

use super::{Terrain, Tuile};
use crate::batiments::LieuDit;

/// Lieux à occuper que la carte connaît, par tile : leur bâtiment en prend le modèle.
pub(crate) type LieuxDits = Arc<BTreeMap<TileId, Vec<LieuDit>>>;

/// D'autres retouches à montrer : celles du scénario que l'éditeur a ouvert (G-06).
#[derive(Message, Debug, Clone)]
pub(crate) struct Retoucher(pub(crate) Retouches);

/// Les monuments à montrer au lieu de ceux du serveur : l'éditeur y met ceux du mod qu'il écrit (B-02).
#[derive(Message, Debug, Clone)]
pub(crate) struct MontrerMonuments(pub(crate) Vec<Monument>);

/// Les lieux à occuper, une fois ceux de la carte reçus ([`crate::carte_lieux`]).
#[derive(Message, Debug, Clone)]
pub(crate) struct SituerLieux(pub(crate) LieuxDits);

/// Donne leur modèle aux bâtiments des lieux à occuper : les tiles déjà lues, ou en train de l'être, où ils changent
/// sont à relire.
pub(super) fn situer_lieux(mut lus: MessageReader<SituerLieux>, mut terrain: ResMut<Terrain>) {
    let Some(SituerLieux(v)) = lus.read().last() else { return };
    let t = &mut *terrain;
    let change = |id: &TileId| t.lieux.get(id) != v.get(id);
    let posees = t.tiles.iter().filter(|(_, x)| matches!(x, Tuile::Prete { bati: Some(_), .. })).map(|(id, _)| *id);
    let a_relire: Vec<TileId> = posees.chain(t.decodages.iter().map(|d| d.0)).filter(change).collect();
    t.retouches.perimees.extend(a_relire);
    t.lieux = v.clone();
}

/// Cache les bâtiments que ces monuments habillent et rend les autres : les tiles posées qui en portent sont à relire.
pub(super) fn montrer_monuments(mut lus: MessageReader<MontrerMonuments>, mut terrain: ResMut<Terrain>) {
    let Some(MontrerMonuments(v)) = lus.read().last() else { return };
    let voulus: BTreeSet<u64> = v.iter().flat_map(|m| m.batiments.iter().copied()).collect();
    let t = &mut *terrain;
    let changes: BTreeSet<u64> = t.habilles.symmetric_difference(&voulus).copied().collect();
    if changes.is_empty() {
        return;
    }
    let porte = |x: &Tuile| match x {
        Tuile::Prete { bati: Some(b), .. } => b.bats.iter().any(|b| changes.contains(&b.id)),
        _ => false,
    };
    t.retouches.perimees.extend(t.tiles.iter().filter(|(_, x)| porte(x)).map(|(id, _)| *id));
    t.habilles = Arc::new(voulus);
}

/// Retouche le terrain comme l'éditeur le demande.
pub(super) fn retoucher(mut lus: MessageReader<Retoucher>, mut terrain: ResMut<Terrain>) {
    if let Some(Retoucher(r)) = lus.read().last() {
        terrain.retouches.remplacer(r.clone());
    }
}

/// Ce qu'on en sait, et les tiles à relire quand il change. Une tile relue reste posée jusqu'à ce que sa nouvelle
/// version soit prête : le sol ne disparaît pas sous la caméra.
#[derive(Default)]
pub(super) struct Apprises {
    /// Les retouches, une fois le catalogue reçu.
    pub connues: Option<Arc<Retouches>>,
    /// Scénario dont elles viennent ; vide : les mods seuls.
    scenario: String,
    /// Tiles que d'autres retouches ont pu servir à décoder (derrière le menu, avant de connaître la partie) : à relire.
    perimees: BTreeSet<TileId>,
    /// Tiles posées dont la nouvelle version est demandée.
    pub relues: BTreeSet<TileId>,
    /// Versions que des tiles relues viennent de remplacer : leurs entités et leurs maillages sont à rendre.
    pub remplacees: Vec<Tuile>,
}

impl Apprises {
    /// Apprend celles des mods et du scénario `scenario`, que donne `lire`. Un nom vide, l'état du serveur n'est pas
    /// connu, ou ne l'est plus : les mods seuls, ou ce qu'on savait déjà.
    pub fn apprendre(&mut self, scenario: &str, lire: impl FnOnce() -> Retouches) {
        if self.connues.is_some() && (scenario.is_empty() || self.scenario == scenario) {
            return;
        }
        self.scenario = scenario.to_owned();
        self.remplacer(lire());
    }

    /// Change les retouches : les tiles où elles diffèrent sont à relire, sauf si seuls les dégâts de départ changent
    /// (ceux qu'on montre viennent du serveur).
    pub fn remplacer(&mut self, nouvelles: Retouches) {
        let anciennes = self.connues.take().unwrap_or_default();
        let touchees = anciennes.iter().chain(nouvelles.iter()).map(|(t, _)| t);
        let utile = |r: &Retouches, t| {
            let mut r = r.de(t).cloned().unwrap_or_default();
            r.endommages.clear();
            r
        };
        self.perimees.extend(touchees.filter(|t| utile(&anciennes, *t) != utile(&nouvelles, *t)));
        self.connues = Some(Arc::new(nouvelles));
    }

    /// La tile `t`, posée, est à redemander ; pas tant que la demande précédente n'est pas revenue.
    pub fn a_relire(&self, t: TileId) -> bool {
        self.perimees.contains(&t) && !self.relues.contains(&t)
    }

    /// Note que la tile `t` se demande : elle ne se décodera qu'avec les retouches d'aujourd'hui. Vrai si elle est
    /// `posee` : elle le reste en attendant.
    pub fn redemander(&mut self, t: TileId, posee: bool) -> bool {
        self.perimees.remove(&t);
        if posee {
            self.relues.insert(t);
        }
        posee
    }

    /// La nouvelle version de la tile `t` n'est pas venue ; `encore` : à redemander. Faux : on ne la relisait pas.
    pub fn manquer(&mut self, t: TileId, encore: bool) -> bool {
        let relue = self.relues.remove(&t);
        if relue && encore {
            self.perimees.insert(t);
        }
        relue
    }
}

#[cfg(test)]
pub(super) mod tests {
    use beta1_common::catalogue::{BatimentAjoute, BatimentDesigne, Batiments};

    use super::super::essais::tile_en;
    use super::*;

    /// Un bâtiment de `[x0, x1] × [y0, y1]` (m) ajouté dans `tile`.
    pub fn ajout(tile: TileId, [x0, x1]: [i32; 2], [y0, y1]: [i32; 2]) -> BatimentAjoute {
        BatimentAjoute {
            tile,
            contour: [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|p| p.map(|v| v * 16)).to_vec(),
            porte: 0,
            nature: 0,
            usage: 0,
            leger: false,
            hauteur_dm: 60,
            toit_dm: 0,
            etages: 2,
            logements: 1,
            perte: 0,
        }
    }

    #[test]
    fn retouches_apprises_avec_le_scenario() {
        // Un mod retouche une tile, le scénario une autre.
        let (a, b) = (tile_en(146), tile_en(150));
        let supprimes = vec![BatimentDesigne { tile: a, batiment: 7 }];
        let mods = Batiments { supprimes, ..Batiments::default() };
        let scenario = Batiments { ajoutes: vec![ajout(b, [0, 10], [0, 10])], ..Batiments::default() };
        let connues = |k: &Apprises| k.connues.as_ref().map(|r| [a, b].map(|t| r.de(t).is_some()));

        let mut k = Apprises::default();
        k.apprendre("", || Retouches::new([&mods]));
        assert_eq!(connues(&k), Some([true, false]));
        assert_eq!(std::mem::take(&mut k.perimees), [a].into(), "lue avant le catalogue, elle serait fausse");
        // La partie est connue : seule la tile que son scénario retouche est à relire.
        k.apprendre("officiel", || Retouches::new([&mods, &scenario]));
        assert_eq!(connues(&k), Some([true, true]));
        assert_eq!(std::mem::take(&mut k.perimees), [b].into());
        // Rien de neuf, puis le serveur ne répond plus.
        for nom in ["officiel", ""] {
            k.apprendre(nom, || panic!("déjà lu"));
        }
        assert!(connues(&k) == Some([true, true]) && k.perimees.is_empty());
    }

    /// Les lieux de la carte arrivent après les tiles : celles où il y en a se relisent, les autres non.
    #[test]
    fn les_lieux_a_occuper_font_relire_leurs_tiles() {
        use super::super::decodage::tests::decodee;
        use crate::batiments::tests::{bat, rect};
        use crate::batiments::{Bati, Vocation};
        let (avec, sans, mer) = (tile_en(146), tile_en(147), tile_en(150));
        let mut t = Terrain::default();
        for id in [avec, sans] {
            let mut d = decodee(id);
            d.bati = Some(Bati::new(vec![bat(1, rect(0.0, 0.0, 12.0, 12.0))]));
            t.tiles.insert(id, Tuile::prete(d, 0));
        }
        t.tiles.insert(mer, Tuile::Absente);
        let un = |pos| vec![LieuDit { vocation: Vocation::Gare, pos }];
        let mut app = App::new();
        app.insert_resource(t).add_message::<SituerLieux>().add_systems(Update, situer_lieux);
        let mut dire = |lieux: [(TileId, Vec<LieuDit>); 2]| {
            app.world_mut().write_message(SituerLieux(Arc::new(lieux.into())));
            app.update();
            std::mem::take(&mut app.world_mut().resource_mut::<Terrain>().retouches.perimees)
        };
        assert_eq!(dire([(avec, un([0.0; 2])), (mer, un([0.0; 2]))]), [avec].into());
        assert!(dire([(avec, un([0.0; 2])), (mer, un([5.0; 2]))]).is_empty(), "rien n'y change");
        assert_eq!(dire([(avec, un([9.0, 0.0])), (sans, un([0.0; 2]))]), [avec, sans].into());
    }

    #[test]
    fn une_tile_se_relit_sans_disparaitre() {
        let (a, b) = (tile_en(146), tile_en(150));
        let retouches =
            |t| Retouches::new([&Batiments { ajoutes: vec![ajout(t, [0, 10], [0, 10])], ..Batiments::default() }]);
        let mut k = Apprises::default();
        k.remplacer(retouches(a));
        assert!(k.a_relire(a) && !k.a_relire(b));
        // Pas encore posée : une demande ordinaire. Posée : elle le reste.
        assert!(!k.redemander(a, false) && !k.a_relire(a) && k.relues.is_empty());
        k.remplacer(retouches(b));
        assert!(k.redemander(a, true) && k.relues.contains(&a) && !k.a_relire(a));
        // Changée pendant la demande : à relire encore, une fois celle-ci revenue.
        k.remplacer(retouches(a));
        assert!(!k.a_relire(a));
        assert!(k.manquer(a, false) && k.a_relire(a));
        // Le serveur demande d'attendre : elle se redemandera.
        assert!(k.redemander(a, true) && k.manquer(a, true) && k.a_relire(a));
        assert!(!k.manquer(b, true), "on ne la relisait pas");
        // Des dégâts de plus : rien à relire.
        k.perimees.clear();
        let endommages = vec![(BatimentDesigne { tile: b, batiment: 7 }, 255)];
        let ajoutes = vec![BatimentAjoute { perte: 128, ..ajout(a, [0, 10], [0, 10]) }];
        k.remplacer(Retouches::new([&Batiments { ajoutes, endommages, ..Batiments::default() }]));
        assert!(k.perimees.is_empty());
    }
}
