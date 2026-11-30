//! Client natif Linux (outil de développement, F-04 : le jeu reste servi au
//! navigateur). Serveur : variable `LBDF_SERVEUR` (défaut
//! `https://srv.labatailledefrance.fr`) ; le WebSocket est `/ws` sur le même
//! hôte, sauf `LBDF_WS` (`ws://127.0.0.1:7425` pour un serveur de jeu local).

fn main() {
    beta1_client::lancer();
}
