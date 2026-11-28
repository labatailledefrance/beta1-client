//! Ce que le client sait du serveur : statut de la connexion, dernier tick,
//! caméra de départ, zombies proches de sa vue.

use std::collections::BTreeMap;

use beta1_common::geo::{Pos, TileId};
use beta1_common::protocol::{ClientMessage, FINGERPRINT, RejectReason, ServerMessage, TICKS_PER_SECOND};

/// Statut de la connexion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionStatus {
    /// En attente de la réponse au handshake.
    Connecting,
    /// Handshake accepté.
    Connected,
    /// Rejeté par le serveur.
    Rejected(RejectReason),
    /// Connexion fermée.
    Closed,
}

/// Zombies reçus au dernier état.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ZombiesVus {
    /// Tick de ces positions.
    pub tick: u64,
    /// Positions et caps (radians).
    pub zombies: Vec<(Pos, f32)>,
    /// Zombies dans le rayon de la vue, y compris ceux que le budget a laissés de côté.
    pub total: u32,
}

/// État connu du client.
#[derive(Debug, Clone, PartialEq)]
pub struct ClientState {
    /// Statut de la connexion.
    pub status: ConnectionStatus,
    /// Dernier tick reçu.
    pub tick: Option<u64>,
    /// Caméra de départ donnée par le serveur.
    pub camera: Option<Pos>,
    /// Zombies proches de la vue.
    pub zombies: ZombiesVus,
    /// Densité par tile : niveaux des 400 cases de 50 m (dernière reçue pour chaque tile).
    pub densites: BTreeMap<TileId, Vec<u8>>,
    /// Incrémenté à chaque message de densités (la couche se repeint).
    pub version_densites: u64,
    /// Messages invalides reçus (ignorés).
    pub invalid: u64,
}

impl Default for ClientState {
    fn default() -> Self {
        ClientState {
            status: ConnectionStatus::Connecting,
            tick: None,
            camera: None,
            zombies: ZombiesVus::default(),
            densites: BTreeMap::new(),
            version_densites: 0,
            invalid: 0,
        }
    }
}

/// Premier message à envoyer.
pub fn hello() -> Vec<u8> {
    ClientMessage::Hello { fingerprint: FINGERPRINT }.encode()
}

impl ClientState {
    /// Applique un message du serveur.
    pub fn receive(&mut self, bytes: &[u8]) {
        match (ServerMessage::decode(bytes), self.status) {
            (Ok(ServerMessage::Welcome { tick, camera }), ConnectionStatus::Connecting) => {
                self.status = ConnectionStatus::Connected;
                self.tick = Some(tick);
                self.camera = Some(camera);
            }
            (Ok(ServerMessage::Rejected { reason }), ConnectionStatus::Connecting) => {
                self.status = ConnectionStatus::Rejected(reason)
            }
            (Ok(ServerMessage::State { tick }), ConnectionStatus::Connected) => self.tick = Some(tick),
            (Ok(ServerMessage::Zombies { tick, ancre, total, zombies }), ConnectionStatus::Connected) => {
                self.zombies =
                    ZombiesVus { tick, total, zombies: zombies.iter().map(|z| (z.pos(ancre), z.cap())).collect() };
            }
            (Ok(ServerMessage::Densites { tiles, .. }), ConnectionStatus::Connected) => {
                for t in tiles {
                    self.densites.insert(t.tile, t.niveaux);
                }
                self.version_densites += 1;
            }
            // Message valide hors de propos, ou invalide : ignoré, compté.
            _ => self.invalid += 1,
        }
    }
    /// Oublie les densités des tiles à plus de `distance` mètres de `centre`.
    pub fn oublier_densites(&mut self, centre: Pos, distance: f32) {
        self.densites.retain(|t, _| centre.distance(Pos { tile: *t, local: [0.0, 0.0] }) <= distance);
    }

    /// Rayon dans lequel les zombies sont dessinés un par un (m depuis `centre`) :
    /// tout le kilomètre si le budget a suffi, sinon jusqu'au plus lointain reçu.
    pub fn rayon_individuel(&self, centre: Pos) -> f32 {
        let z = &self.zombies;
        if z.zombies.is_empty() || z.total as usize <= z.zombies.len() {
            return beta1_common::protocol::RAYON_MAX;
        }
        z.zombies.iter().map(|(p, _)| centre.distance(*p)).fold(0.0, f32::max)
    }

    /// Connexion fermée.
    pub fn close(&mut self) {
        if !matches!(self.status, ConnectionStatus::Rejected(_)) {
            self.status = ConnectionStatus::Closed;
        }
    }
    /// Ligne d'état affichée au joueur.
    pub fn status_line(&self) -> String {
        match self.status {
            ConnectionStatus::Connecting => "Connexion au serveur…".to_owned(),
            ConnectionStatus::Connected => match self.tick {
                Some(t) => {
                    let z = &self.zombies;
                    let vus = if z.total as usize > z.zombies.len() {
                        format!("{} sur {} à moins de 1 km", zombies(z.zombies.len() as u32), z.total)
                    } else {
                        format!("{} à moins de 1 km", zombies(z.total))
                    };
                    format!("Connecté — tick {t} ({:.1} s de jeu) — {vus}", t as f64 / f64::from(TICKS_PER_SECOND))
                }
                None => "Connecté".to_owned(),
            },
            ConnectionStatus::Rejected(RejectReason::Version) => {
                "Nouvelle version du jeu : rechargez la page.".to_owned()
            }
            ConnectionStatus::Rejected(RejectReason::Full) => "Serveur plein.".to_owned(),
            ConnectionStatus::Rejected(RejectReason::Invalid) => "Refusé par le serveur.".to_owned(),
            ConnectionStatus::Closed => "Connexion perdue.".to_owned(),
        }
    }
}

/// « 1 zombie », « 2 zombies ».
fn zombies(n: u32) -> String {
    if n < 2 { format!("{n} zombie") } else { format!("{n} zombies") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use beta1_common::geo::TileId;
    use beta1_common::protocol::ZombieVu;

    const BREST: Pos = Pos { tile: TileId { ix: 146, iy: 6839 }, local: [0.0, 0.0] };

    #[test]
    fn densites_recues_puis_oubliees() {
        use beta1_common::protocol::DensiteTile;
        let mut s = ClientState::default();
        s.receive(&ServerMessage::Welcome { tick: 1, camera: BREST }.encode());
        let loin = TileId { ix: 160, iy: 6839 };
        let tiles = [BREST.tile, loin].map(|tile| DensiteTile { tile, niveaux: vec![3; 400] }).to_vec();
        s.receive(&ServerMessage::Densites { tick: 40, tiles }.encode());
        assert_eq!((s.densites.len(), s.version_densites), (2, 1));
        s.oublier_densites(BREST, 10_000.0);
        assert_eq!(s.densites.keys().copied().collect::<Vec<_>>(), [BREST.tile]);
        // Budget suffisant : tout le kilomètre ; sinon, jusqu'au plus lointain reçu.
        assert_eq!(s.rayon_individuel(BREST), 1000.0);
        let z = ZombieVu::new(BREST.tile, BREST.offset([300.0, 0.0]), 0.0).unwrap();
        s.receive(&ServerMessage::Zombies { tick: 2, ancre: BREST.tile, total: 9, zombies: vec![z] }.encode());
        assert!((s.rayon_individuel(BREST) - 300.0).abs() < 0.1);
    }

    #[test]
    fn camera_puis_zombies() {
        let mut s = ClientState::default();
        s.receive(&ServerMessage::Welcome { tick: 10, camera: BREST }.encode());
        assert_eq!(s.camera, Some(BREST));
        let z = ZombieVu::new(BREST.tile, BREST.offset([12.3, -4.5]), 1.0).unwrap();
        s.receive(&ServerMessage::Zombies { tick: 12, ancre: BREST.tile, total: 3, zombies: vec![z] }.encode());
        assert_eq!((s.zombies.tick, s.zombies.total, s.zombies.zombies.len()), (12, 3, 1));
        assert!(s.zombies.zombies[0].0.distance(BREST.offset([12.3, -4.5])) < 0.08);
        s.receive(&ServerMessage::State { tick: 12 }.encode());
        assert!(s.status_line().contains("1 zombie sur 3 à moins de 1 km"), "{}", s.status_line());
    }

    #[test]
    fn handshake_puis_etats() {
        let mut s = ClientState::default();
        assert_eq!(ClientMessage::decode(&hello()), Ok(ClientMessage::Hello { fingerprint: FINGERPRINT }));
        s.receive(&ServerMessage::State { tick: 3 }.encode());
        assert_eq!((s.status, s.tick, s.invalid), (ConnectionStatus::Connecting, None, 1));
        s.receive(&ServerMessage::Welcome { tick: 10, camera: BREST }.encode());
        s.receive(&ServerMessage::State { tick: 12 }.encode());
        assert_eq!((s.status, s.tick), (ConnectionStatus::Connected, Some(12)));
        assert!(s.status_line().contains("tick 12"));
    }

    #[test]
    fn rejet_de_version_garde_son_message() {
        let mut s = ClientState::default();
        s.receive(&ServerMessage::Rejected { reason: RejectReason::Version }.encode());
        s.close();
        assert_eq!(s.status, ConnectionStatus::Rejected(RejectReason::Version));
        assert!(s.status_line().contains("rechargez"));
    }

    #[test]
    fn octets_invalides_ignores() {
        let mut s = ClientState::default();
        s.receive(&[0xFF, 1, 2]);
        s.receive(&[]);
        assert_eq!((s.status, s.invalid), (ConnectionStatus::Connecting, 2));
    }
}
