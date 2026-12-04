//! La Bataille de France : client natif (Linux, Windows, macOS). Serveur : variable
//! `LBDF_SERVEUR` (défaut `https://srv.labatailledefrance.fr`) ; le WebSocket
//! est `/ws` sur le même hôte, sauf `LBDF_WS` (`ws://127.0.0.1:7425` pour un
//! serveur de jeu local).

fn main() {
    beta1_client::lancer();
}
