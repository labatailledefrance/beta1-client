//! Ce que les joueurs se disent (H-03) : la discussion et les signaux posés sur la carte, reçus du serveur, et le pseudo sous
//! lequel on parle. Rien n'est réservé ni vérifié : deux joueurs peuvent porter le même pseudo. Logique pure ; la fenêtre est
//! dans [`crate::interface`].

use bevy::prelude::Resource;

use beta1_common::geo::Pos;
use beta1_common::protocol::{ClientMessage, MAX_PSEUDO, MAX_TEXTE, Parole, TICKS_PER_SECOND, propre};

/// Paroles gardées.
const GARDEES: usize = 200;
/// Une parole reste à l'écran, la discussion fermée (s).
pub const LUE: u64 = 20;
/// Un signal reste sur la carte (s).
pub const SIGNALEE: u64 = 60;
/// Le serveur ne prend que [`RAFALE`] paroles d'affilée, puis une toutes les deux secondes : au-delà, on ne l'envoie pas.
const RAFALE: usize = 6;
const REPOS: f32 = 2.0;
/// Préférence où se garde le pseudo.
const PREFERENCE: &str = "pseudo";

/// Les dernières paroles, les plus vieilles d'abord.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Discussion(pub Vec<Parole>);

impl Discussion {
    /// Reçoit la suite. Un serveur relancé reprend ses numéros au début : ce qu'on avait est d'avant.
    pub fn recevoir(&mut self, suite: Vec<Parole>) {
        if let (Some(derniere), Some(premiere)) = (self.0.last(), suite.first())
            && premiere.numero <= derniere.numero
        {
            self.0.clear();
        }
        self.0.extend(suite);
        self.0.drain(..self.0.len().saturating_sub(GARDEES));
    }

    /// Celles d'il y a moins de `secondes`, au tick `tick`.
    pub fn recentes(&self, tick: u64, secondes: u64) -> impl Iterator<Item = &Parole> {
        let limite = secondes * u64::from(TICKS_PER_SECOND);
        self.0.iter().filter(move |p| tick.saturating_sub(p.tick) < limite)
    }

    /// Signaux encore sur la carte : la parole, et où.
    pub fn signaux(&self, tick: u64) -> impl Iterator<Item = (&Parole, Pos)> {
        self.recentes(tick, SIGNALEE).filter_map(|p| Some((p, p.lieu?)))
    }
}

/// Ce qui suit le pseudo, sur la ligne d'une parole.
pub fn suite(p: &Parole) -> String {
    match (p.lieu, p.texte.is_empty()) {
        (None, _) => format!(" : {}", p.texte),
        (Some(_), true) => " signale un lieu".to_owned(),
        (Some(_), false) => format!(" signale : {}", p.texte),
    }
}

/// Pseudo du joueur, gardé d'une partie à l'autre.
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct Pseudo(pub String);

impl Default for Pseudo {
    fn default() -> Self {
        Pseudo("Joueur".to_owned())
    }
}

impl Pseudo {
    /// Celui qu'on a tapé ; rien de lisible : celui d'office.
    pub fn saisi(texte: &str) -> Pseudo {
        let p = propre(texte, MAX_PSEUDO);
        if p.is_empty() { Pseudo::default() } else { Pseudo(p) }
    }

    /// Celui de la dernière fois.
    pub fn charger() -> Pseudo {
        Pseudo::saisi(&crate::dossiers::lire_pref(PREFERENCE).unwrap_or_default())
    }

    /// Le garde pour la prochaine fois.
    pub fn garder(&self) {
        crate::dossiers::ecrire_pref(PREFERENCE, &self.0);
    }
}

/// Ce qu'on a envoyé, pour ne pas dépasser ce que le serveur prend.
#[derive(Debug, Default)]
pub struct Debit(Vec<f32>);

impl Debit {
    /// Une parole de plus part-elle, à l'instant `maintenant` (s) ?
    pub fn prendre(&mut self, maintenant: f32) -> bool {
        self.0.retain(|t| maintenant - t < REPOS * RAFALE as f32);
        let libre = self.0.len() < RAFALE;
        if libre {
            self.0.push(maintenant);
        }
        libre
    }
}

/// Le message de qui dit `texte`, à `lieu` si c'est un signal ; `None` : il n'y a rien à dire.
pub fn message(pseudo: &Pseudo, texte: &str, lieu: Option<Pos>) -> Option<ClientMessage> {
    let texte = propre(texte, MAX_TEXTE);
    if texte.is_empty() && lieu.is_none() {
        return None;
    }
    Some(ClientMessage::Parler { auteur: pseudo.0.clone(), texte, lieu })
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;

    const ICI: Pos = Pos { tile: TileId { ix: 146, iy: 6837 }, local: [0.0; 2] };

    fn parole(numero: u32, tick: u64, lieu: Option<Pos>) -> Parole {
        Parole { numero, tick, auteur: "Marin".into(), couleur: 1, texte: numero.to_string(), lieu }
    }

    #[test]
    fn la_suite_s_ajoute_et_un_serveur_relance_recommence() {
        let mut d = Discussion::default();
        d.recevoir((0..150).map(|n| parole(n, 0, None)).collect());
        d.recevoir((150..210).map(|n| parole(n, 0, None)).collect());
        assert_eq!((d.0.len(), d.0[0].numero), (GARDEES, 10));
        d.recevoir(vec![parole(0, 0, None)]);
        assert_eq!(d.0.len(), 1);
    }

    #[test]
    fn elles_passent_les_signaux_restent_plus_longtemps() {
        let mut d = Discussion::default();
        d.recevoir(vec![parole(0, 100, Some(ICI)), parole(1, 100, None)]);
        let s = u64::from(TICKS_PER_SECOND);
        assert_eq!((d.recentes(100 + 19 * s, LUE).count(), d.recentes(100 + 20 * s, LUE).count()), (2, 0));
        assert_eq!((d.signaux(100 + 59 * s).count(), d.signaux(100 + 60 * s).count()), (1, 0));
    }

    #[test]
    fn une_parole_se_lit_en_une_ligne() {
        let muette = Parole { texte: String::new(), ..parole(1, 0, Some(ICI)) };
        let lignes = [parole(1, 0, None), parole(2, 0, Some(ICI)), muette].map(|p| p.auteur.clone() + &suite(&p));
        assert_eq!(lignes, ["Marin : 1", "Marin signale : 2", "Marin signale un lieu"]);
    }

    #[test]
    fn on_ne_dit_pas_rien_ni_trop_vite() {
        let p = Pseudo("Marin".into());
        assert_eq!(message(&p, "  ", None), None);
        assert!(message(&p, " ", Some(ICI)).is_some() && message(&p, " bonjour ", None).is_some());
        assert_eq!([" \n", " Le  Breton "].map(Pseudo::saisi), [Pseudo::default(), Pseudo("Le Breton".into())]);
        let mut d = Debit::default();
        assert_eq!((0..8).filter(|_| d.prendre(1.0)).count(), RAFALE);
        assert!(!d.prendre(12.0) && d.prendre(13.5));
    }
}
