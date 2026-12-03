//! API du client pour une application hôte : l'éditeur de scénario (`beta1-editor`).
//!
//! L'hôte construit l'application en [`Mode::Editeur`] ([`application`]), y ajoute ses
//! plugins, puis la lance. Il a alors le monde (relief, bâtiments, arbres, carte, globe),
//! la caméra et la connexion au serveur (catalogue et affichage reçus au handshake, dans
//! [`StateRes`]), sans l'interface du jeu ni ce que le serveur simule. Il pose ses
//! modèles en remplissant [`PosesVehicules`] entre [`EtapeImage::Dessin`] et
//! [`EtapeImage::Modeles`], trouve le sol sous le curseur avec [`sous`], et signale son
//! interface par [`InterfaceExterne`] (les clics qui y tombent ne vont pas à la caméra).
//!
//! Analogie : le client devient une bibliothèque, comme `client-go` sous `kubectl` ;
//! l'éditeur est un autre binaire sur la même bibliothèque, qui suit ses versions.

pub use crate::app::{
    ChargementRes, EtapeImage, GlobeRes, Mode, Sous, StateRes, VueRes, application, jeu_ouvert, modele_de, sol, sous,
};
pub use crate::interface::charte;
pub use crate::interface::{InterfaceExterne, SourisSurInterface};
pub use crate::terrain::Terrain;
pub use crate::vehicules::{PoseVehicule, PosesVehicules, VehiculesRes};
