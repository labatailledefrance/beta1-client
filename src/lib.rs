//! La Bataille de France, beta 1 : client natif (Linux, Windows). Il affiche l'état reçu
//! du serveur et envoie des ordres ; il ne simule rien (F-01).
//!
//! - [`grain`] : tableaux de textures en RGBA (arbres, effets), niveaux réduits (logique pure) ;
//! - [`herbes`] : hautes herbes près de la caméra, semis et maillage (logique pure) ;
//! - [`matieres`] : matières des murs, des toits, du sol et des chaussées, `surfaces.p24s` (logique pure) ;
//! - [`cache`] : cache persistant sur disque des fichiers immuables, clés et intégrité (logique pure) ;
//! - [`ciel`] : jour et nuit, soleil, lune, nuages, brume, heure légale, résumé de la météo (logique pure) ;
//! - [`atmosphere`] : couleur du ciel sans nuage, d'après la hauteur du soleil (logique pure) ;
//! - [`ouverture`] : écran d'ouverture, organismes qui fournissent les données, en fondu (logique pure) ;
//! - [`chargement`] : écran de chargement au démarrage, étapes et avancement (logique pure) ;
//! - [`introduction`] : textes du scénario après le chargement, en fondu (logique pure) ;
//! - [`selection`] : sélection des unités, textes du catalogue (logique pure) ;
//! - [`commandement`] : affichage Commandement, cartes de la sélection, ordres possibles, symboles APP-6 (logique pure) ;
//! - [`inventaire`] : provisions des soldats choisis, additionnées (logique pure) ;
//! - [`state`] : ce que le client sait du serveur (logique pure, testée en natif) ;
//! - [`donnees`] : publications de tiles et d'assets du serveur de données (logique pure) ;
//! - [`carte`] : carte de fond, tuiles de la pyramide à demander et leurs pixels (logique pure) ;
//! - [`densite`] : couche de densité des zombies (logique pure) ;
//! - [`plages`] : plages HTTP regroupées par paquet (logique pure) ;
//! - [`departements`] : code et nom des départements (logique pure) ;
//! - [`population`] : population de toutes les tiles, la France vue de loin (logique pure) ;
//! - [`repli`] : repli face à la limite de débit (429), attente exponentielle (logique pure) ;
//! - [`options`] : réglages du joueur, graphismes, volumes du son et touches réattribuables, fichiers de préférences (logique pure) ;
//! - [`accessibilite`] : réglages d'accessibilité (police, couleurs pour daltoniens, échelle, contraste, caméra, épilepsie ; logique pure) ;
//! - [`relief`] : relief des tiles, niveaux de détail, maillage (logique pure) ;
//! - [`arbres`] : arbres semés d'après l'occupation du sol, densité réaliste, posés par morceaux de 125 m (logique pure) ;
//! - [`modeles_arbres`] : modèles d'arbres faits par le projet, trois niveaux de détail, version brûlée et silhouette (`arbres.p24a` v3, textures `arbres.p24t` ; logique pure) ;
//! - [`saisons`] : feuillage des arbres selon le jour de l'année et les saisons du mod : couleurs d'automne, chute, repousse (logique pure) ;
//! - [`ombres`] : ombres du soleil, les cascades lointaines gardées d'une image à l'autre ;
//! - [`etapes`] : les étapes d'une image, ce qui vient avant quoi ;
//! - [`essayage`] : shaders relus pendant que le jeu tourne (`LBDF_SHADERS`) ;
//! - [`batiments`] : bâtiments des tiles, hauteur, toit, maillage par morceaux de 250 m (logique pure) ;
//! - [`sol`] : sol des tiles, une classe par case de 2 m (occupation, routes, bâti, pentes ; logique pure) ;
//! - [`territoires`] : une vue par zone de projection, liste et cadrage (logique pure) ;
//! - [`vue`] : caméra en orbite, origine du rendu, vue envoyée au serveur (logique pure) ;
//! - [`maillage`] : morceaux du globe, rectangles drapés sur l'ellipsoïde (logique pure) ;
//! - [`lieux`] : lieux d'intérêt, boutons par catégorie (logique pure) ;
//! - [`garnisons`] : qui doit tenir un lieu, et où il en est (logique pure) ;
//! - `edifice` : bâtiments et constructions qu'on désigne d'un clic, ce qu'en dit leur fiche ; `renvois` : la fiche de
//!   l'encyclopédie de ce qui est sous la souris (Alt + clic ; logique pure) ;
//! - [`designation`] : ce que fera le prochain clic : surbrillance, choix possibles, éclat ;
//!   [`curseurs`] en fait un curseur ;
//! - [`roulage`] : assiette et suspension des véhicules, chemin de leurs roues ; [`roues`] : les roues et les chenilles des
//!   modèles, qui tournent et braquent (logique pure) ;
//! - [`avancement`] : barres de progression des actions en cours ; [`actions`] : leur nom, ce
//!   qu'en dit le panneau de sélection et leur place à l'écran (logique pure) ;
//! - [`ambiance`] : vent sans fin et bruits de fond sans raccord ;
//! - [`globe`] : repère du globe, bascule carte ↔ globe, vols entre territoires (logique pure) ;
//! - [`tutoriels`] : les films des tutoriels, et ce qui se voit dessus à un instant donné (logique pure) ;
//! - [`editeur`] : éditeur de scénario (`--editeur`, ou l'entrée du menu principal), qui écrit
//!   le TOML du scénario d'un mod ;
//! - `reseau`, `disque`, `dossiers` et `app` : réseau, cache sur disque, dossiers de l'utilisateur
//!   selon le système et application Bevy.

pub mod accessibilite;
pub mod accostages;
pub mod actions;
pub mod ambiance;
pub mod annonces;
pub mod annuaire;
pub mod arbres;
pub mod atmosphere;
pub mod avancement;
pub mod bassins;
pub mod batiments;
pub mod cache;
pub mod cargaison;
pub mod carte;
pub mod cellules;
pub mod chargement;
pub mod chargeurs;
pub mod ciel;
pub mod cinema;
pub mod colons;
pub mod commandement;
mod communes;
pub mod coques;
pub mod crateres;
pub mod credits;
pub mod curseurs;
pub mod densite;
pub mod depannage;
pub mod departements;
pub mod designation;
pub mod discussion;
pub mod donnees;
pub mod dose;
pub mod editeur;
pub mod emballage;
pub mod energie;
pub mod entretien;
pub mod essayage;
pub mod etapes;
pub mod extrapolation;
pub mod fond;
pub mod fret;
pub mod fumee;
pub mod garnisons;
pub mod globe;
pub mod grain;
pub mod grands_ouvrages;
mod groupements;
pub mod haute_mer;
pub mod herbes;
pub mod instruction;
pub mod introduction;
pub mod inventaire;
pub mod itineraires;
pub mod joueurs;
pub mod lancement;
pub mod lieux;
mod liseres;
pub mod maillage;
pub mod matieres;
pub mod mobilier;
pub mod mobilisation;
pub mod modeles_arbres;
pub mod modeles_vehicules;
pub mod monuments;
mod naufrages;
pub mod nombres;
pub mod nuages;
pub mod ombres;
pub mod options;
pub mod ordres;
pub mod organigramme;
pub mod ouverture;
pub mod panaches;
pub mod passants;
pub mod plages;
pub mod poches;
pub mod point_zero;
pub mod pompiers;
pub mod population;
pub mod production;
pub mod recherche;
pub mod relief;
pub mod relief_fin;
pub mod repli;
pub mod roues;
pub mod roulage;
pub mod routes;
pub mod saisons;
pub mod selection;
pub mod serveurs;
pub mod sol;
pub mod soutes;
pub mod state;
pub mod symboles;
pub mod tabliers;
pub mod tarmac;
pub mod tas;
pub mod terrassements;
pub mod territoires;
pub mod textes;
pub mod transports;
pub mod tutoriels;
pub mod vol;
pub mod vue;

/// Aperçus 3D de l'interface : le modèle d'un élément du jeu, qui tourne.
mod allegement;
mod apercus;
mod app;
/// Halo des lumières vives.
mod bloom;
/// Brouillard de guerre : les tiles inactives, ternies.
mod brouillard;
mod calques;
mod carte_lieux;
mod charte;
mod ciel_rendu;
/// Constructions : chantiers et constructions bâties, fantôme de l'affichage Construction.
mod constructions;
// L'interface seule le montre.
mod contenu;
/// Vue contrôle par commune et totaux du bandeau.
mod controle;
/// Couche des ponts touchés, des cratères et des épaves qui coupent une route.
mod coupures;
mod daltonisme;
/// Cache sur disque des fichiers immuables.
mod disque;
/// Dossiers de l'utilisateur (cache, préférences) selon le système.
mod dossiers;
/// Effets du rendu, un à un.
/// Bâtiments et constructions qu'on désigne d'un clic, et ce qu'en dit leur fiche.
mod edifice;
mod effets;
/// Encyclopédie : une fiche par élément du jeu, tirée du catalogue.
mod encyclopedie;
/// Épaves des routes.
mod epaves;
/// Étiquettes au-dessus des toits.
mod etiquettes;
/// Bâtiments types de l'encyclopédie.
mod exemples;
/// Explosions et départs de coup en planches animées.
mod explosions;
/// Fantassins en 3D : le personnage animé de leur type.
mod fantassins;
mod feux;
mod foule;
/// Obus éclairants et leurs fusées ouvertes.
mod fusees;
pub mod grondement;
/// Heure du serveur, estimée en continu entre deux ticks.
mod horloge;
/// Houle : la surface de la mer, au processeur et au shader.
mod houle;
/// Icônes de l'interface, depuis la publication d'assets.
mod icones;
pub mod importance;
/// Couche des constructions utiles, partout, sur la carte.
mod installations;
mod interface;
/// Journal du client sur le disque.
mod journal;
/// Montagnes et côtes au-delà du relief des tiles, jusqu'à l'horizon.
mod lointain;
/// Projecteurs des bases et fusées éclairantes : ce qui éclaire de loin.
mod lueurs;
/// Lumières de la nuit, là où la région a le courant.
mod lumieres;
/// Tampons et blocs de mémoire de la carte graphique, bornés.
mod memoire_graphique;
mod mer;
/// Mesures d'essai (`LBDF_MESURE`) : fluidité, CPU, GPU par passe, ce qui est dessiné.
mod mesure;
/// Couche de la météo du territoire, sur la carte.
mod meteo_carte;
pub mod nucleaire;
/// Repos de l'occlusion ambiante, sur la carte.
mod occlusion;
/// Étiquettes des bâtiments occupés.
mod occupes;
/// Foudre et tonnerre.
mod orages;
/// Mâts et pavillons des lieux à occuper.
mod pavillons;
/// Pistes en service, et ce que les aéronefs choisis peuvent en faire.
mod pistes;
mod pixel;
/// Places libres au-dessus des véhicules, tant qu'on choisit où embarquer.
mod places;
mod plein_ecran;
/// Polices de l'interface, demandées avant tout le reste.
mod polices;
/// Ce que chaque port peut recevoir, sur la carte.
mod ports;
/// Toutes les unités sur la carte et le globe (C-02).
mod positions;
/// Tours de guet où des unités se postent.
mod postes;
pub mod prechargement;
pub mod prevision;
/// Reflet du monde dans la mer.
mod reflets;
mod remises;
mod rendu;
/// Alt + clic : la fiche de l'encyclopédie de ce qui est sous la souris.
mod renvois;
/// Réseau : WebSocket (tungstenite) et requêtes HTTP (ureq), en threads.
mod reseau;
mod securite;
/// Sillage des navires en marche.
mod sillage;
mod sons;
mod soutien;
/// Unités suivies par l'interface : leur itinéraire se demande au serveur.
mod suivi;
mod terrain;
mod trains;
mod transport;
mod vehicules;
/// Contrôle exclusif des régiments (H-03).
mod verrous;
mod volumes;

/// Usage de la ligne de commande.
const USAGE: &str = "usage : labatailledefrance [--editeur [scenario.toml]]";

/// Point d'entrée du client (`src/main.rs`) : le jeu, ou l'éditeur de scénario
/// (`--editeur [scenario.toml]`). Un autre argument est ignoré (ce que le système ajoute
/// parfois au lancement d'une application).
pub fn lancer() -> std::process::ExitCode {
    let mut args = std::env::args_os().skip(1);
    let code = match args.next() {
        Some(a) if a == crate::lancement::ARGUMENT => editeur::lancer(args.next().map(std::path::PathBuf::from)),
        Some(a) if a == "-h" || a == "--help" || a == "--aide" => {
            println!("{USAGE}");
            std::process::ExitCode::SUCCESS
        }
        _ => {
            app::run();
            std::process::ExitCode::SUCCESS
        }
    };
    journal::vider();
    code
}
