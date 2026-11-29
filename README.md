# beta1-client

Client navigateur de la beta 1 de **La Bataille de France** : Bevy compilé en WebAssembly, rendu en **WebGPU seul**. Il affiche l'état reçu du serveur ([beta1-server](https://github.com/labatailledefrance/beta1-server)) et envoie des ordres ; il ne simule rien. Code partagé : [beta1-common](https://github.com/labatailledefrance/beta1-common).

## Construire et lancer

```
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli@0.2.130     # même version que Cargo.lock
cargo build --release --target wasm32-unknown-unknown
wasm-bindgen --target web --no-typescript --remove-name-section --out-dir dist \
  target/wasm32-unknown-unknown/release/beta1_client.wasm
cp web/index.html web/start.js dist/
python3 -m http.server -d dist 8000
```

Puis ouvrir `http://127.0.0.1:8000/?server=ws://127.0.0.1:7425` (serveur local). Sans paramètre, le client se connecte à `/ws` sur le même hôte.

## Vue

Au handshake, le client reçoit le catalogue compilé du serveur (types, textes : `beta1-common`, module `catalogue`) et le garde. Caméra **3D en perspective**, en orbite autour d'un point visé au sol, centré au départ sur la caméra donnée par le serveur au handshake (Brest dans le scénario officiel). De près, le sol est vu en biais (bouton du milieu : tourner autour du point visé, sous 6 km) ; elle se redresse d'aplomb, nord en haut, entre 1,2 et 7 km (carte d'état-major, C-02). Au sol : grille des tiles de 1 km, zombies à moins de 1 km du centre, suivis à l'estime (le serveur n'envoie que les retraits, poses et corrections ; entre deux états, chaque zombie avance selon son cap et sa vitesse, à chaque image). Flèches ou ZQSD (WASD en QWERTY) pour se déplacer, glisser à la souris, molette pour l'échelle, vers le curseur (de 5 cm par pixel au globe entier). **Globe** (C-03) : au-delà de 240 km, la caméra passe au globe, sans saut (la Terre est tournée selon le nord de la grille et à son échelle, et revient au vrai nord plus haut, comme dans P-26) ; terres du monde en gris (masque `monde.bin` de la publication, Natural Earth), mer, graticule de 10° ; la carte de chaque territoire et sa population y sont drapées (à partir des tuiles de 32 km). Le globe est découpé en 648 morceaux de 10° à origine locale, posés en f64 à chaque image. Au-dessus de la mer ou de l'étranger, on ne redescend pas. **Territoires** : une projection par territoire (C-01) ; la liste en haut à droite, ou les touches 1 à 6, fait voler la caméra vers la métropole, les Antilles, la Guyane, La Réunion, Mayotte ou Saint-Pierre-et-Miquelon par le globe (grand cercle), puis la cadre ; à plat, seule la zone courante s'affiche. Au-delà, la densité de la foule par case de 50 m (une image de 20 × 20 pixels par tile, reçue toutes les 2 s), transparente là où les zombies sont dessinés un par un. Tout en bas, la **carte de fond** d'état-major (C-02, C-03) : la pyramide de la publication (`carte/`, onze niveaux de 4 m à 4 km par pixel), au niveau qui suit l'échelle ; mer, estran, champs, prés, bois, eau, bâti et routes, relief ombré, limites de communes de près. Le client sait quels paquets existent par l'index national ; il lit l'index de chaque paquet puis chaque tuile par plage HTTP (fichier entier si le serveur ignore les plages), garde 300 tuiles au plus et laisse les niveaux grossiers dessous en attendant les fins. Au-dessus, la population de chaque tile, un pixel par tile de 1 km (une image par zone de projection) : terre sans zombie sous un voile léger, puis du rouge sombre à l'orange vif, estompée de près ; le client la calcule au départ depuis l'index national de la publication et le `Depart` du `Welcome`, puis applique les comptes reçus (seuls les niveaux qui ont changé voyagent). Les tiles à densité de 50 m la masquent. Ces couches (globe, carte, population, densités) sont des maillages plats dessinés dans l'ordre, sans test de profondeur ; les traits (zombies, unités) sont dessinés par une seconde caméra, par-dessus. **Unités** : chaque soldat est un disque vert (violet s'il est mordu) avec un trait vers son cap ; les tirs récents sont des traits jaunes qui s'estompent ; les zombies en chasse sont orange. Clic : choisir une unité ; Maj + clic : en ajouter ou en retirer une ; Maj + glisser : toutes celles du rectangle ; clic droit : la sélection y va (le serveur la place en formation) ; T : elle tient sa position. La sélection est entourée de jaune, avec son but ; la ligne du bas la résume par type, avec les noms du catalogue. La vue est renvoyée au serveur quand la caméra a bougé de plus de 25 m ; l'origine du rendu est recalée au-delà de 5 km (C-01).

## Données

Au démarrage, le client lit `/publications.json` sur le même hôte. Ce fichier est servi par le serveur de données du chart `game` ([H-06](https://github.com/labatailledefrance/documentation/blob/main/OPEN-PROBLEMS.md#h-06--diffusion-des-tiles)) et donne les chemins des publications courantes, `/tiles/<id>/` et `/assets/<id>/`. Leur contenu est immuable, donc gardé en cache sans expiration. Le client refuse tout autre chemin ou hôte. Il lit ensuite les deux `MANIFESTE` (départements, nombre de fichiers), puis l'index national `index.bin` (1,2 Mo pour la France) et le masque des terres `monde.bin` (0,12 Mo), dont l'empreinte doit être celle du MANIFESTE (sans ligne `monde`, pas de globe) ; si le serveur joue une autre publication que celle des données (pendant une mise à jour), la ligne des données demande de recharger la page. Il charge enfin la police de l'interface, DotGothic16, depuis la publication d'assets. La racine web de l'AssetServer de Bevy est `assets/`, si bien que `assets.load("<id>/…")` lit `/assets/<id>/…`.

En local, sans serveur de données, la ligne des données affiche l'erreur et le reste fonctionne.

En natif, seule la logique (`state`, `donnees`, `vue`, `globe`, `maillage`, `carte`, `selection`…) se compile et se teste : `cargo test`. Le rendu (`app`, `rendu`, shaders WESL intégrés au wasm) ne se compile qu'en wasm32. Le wasm passe de 35 à 46 Mo (9,8 Mo en gzip) avec le rendu 3D de Bevy.

## Image

Construite sur `dhi.io/rust` (bibliothèque standard wasm32 téléchargée par empreinte, signature GPG vérifiée), servie par `dhi.io/nginx` (non root, port 8080, en-têtes COOP, COEP et CSP, compression gzip). Publiée sur ghcr.io avec SBOM et provenance, puis signée (cosign).

Contribution : [CONTRIBUTING.md](https://github.com/labatailledefrance/.github/blob/main/CONTRIBUTING.md). Licence : AGPL-3.0-or-later.
