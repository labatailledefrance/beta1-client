//! La Bataille de France : client natif (Linux, Windows, macOS).
//!
//!     labatailledefrance [--editeur [scenario.toml]]
//!
//! Sans argument, le menu principal ; `--editeur`, l'éditeur de scénario. Essais : la
//! variable `LBDF_SERVEUR` (serveur de données ; le WebSocket est `/ws` sur le même hôte,
//! sauf `LBDF_WS`, `ws://127.0.0.1:7425` pour un serveur de jeu local) rejoint sans menu.

fn main() -> std::process::ExitCode {
    beta1_client::lancer()
}
