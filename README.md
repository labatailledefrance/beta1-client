# beta1-client

Client de **La Bataille de France**, jeu open source de reconquête de la France face aux zombies en 2030 : une application native pour Linux et Windows (Bevy ; rendu Vulkan), dont le binaire s'appelle `labatailledefrance`. Il affiche le monde que simule le serveur ([beta1-server](https://github.com/labatailledefrance/beta1-server)) et lui envoie les ordres des joueurs ; il ne simule rien lui-même. Relief, carte, modèles et sons sont téléchargés à la demande depuis le serveur, puis gardés en cache dans `cache/`, un dossier par serveur (`<hôte>-<scénario>-<publication des tiles>`), à côté de l'exécutable. Son journal est au même endroit : `journal.txt`, et `journal.precedent.txt` quand il a grossi (2 Mio au plus chacun), sans adresse IP, pseudo ni discussion ; là où ce dossier n'est pas inscriptible, tous deux vont dans le dossier de cache de l'utilisateur. Si la connexion se perd en partie, le client cherche trente secondes à la rejoindre et s'y relance à la même vue, sinon il revient au menu. Code partagé avec le serveur : [beta1-common](https://github.com/labatailledefrance/beta1-common).

## Jouer

Il faut l'un de ces systèmes :

- **Linux** x86_64, avec un pilote Vulkan, un bureau Wayland ou X11 et ALSA (`libasound.so.2`, présent sur tout Linux de bureau) ;
- **Windows** 10 ou 11, x86_64.

Télécharger, dans la [dernière release](https://github.com/labatailledefrance/beta1-client/releases/latest), l'archive de son système et sa signature (le fichier du même nom suivi de `.sigstore.json`) :

| Système | Archive |
|---|---|
| Linux | `labatailledefrance-<version>-linux-x86_64.tar.gz` |
| Windows | `labatailledefrance-<version>-windows-x86_64.zip` |

`<version>` est le tag de la release (`v0.15.0`, par exemple). Vérifier la signature ([cosign](https://docs.sigstore.dev/cosign/system_config/installation/)) et la provenance (attestation SLSA, avec [gh](https://cli.github.com)) ; les commandes sont les mêmes sur les deux systèmes, `<archive>` étant le fichier téléchargé :

```
cosign verify-blob <archive> --bundle <archive>.sigstore.json --certificate-identity-regexp '^https://github\.com/labatailledefrance/\.github/\.github/workflows/binaire\.yml@.+$' --certificate-oidc-issuer https://token.actions.githubusercontent.com
gh attestation verify <archive> --owner labatailledefrance
```

Puis décompresser et lancer :

- **Linux** : `tar xzf <archive>`, puis `./labatailledefrance/labatailledefrance`.
- **Windows** : extraire le zip, puis lancer `labatailledefrance\labatailledefrance.exe`. L'exécutable n'a pas de signature reconnue par Windows : SmartScreen affiche « Windows a protégé votre ordinateur » ; cliquer sur « Informations complémentaires », puis sur « Exécuter quand même ».

Une nouvelle version se décompresse par-dessus l'ancienne et garde le cache. Le client s'ouvre sur un menu : **Jouer** rejoint la partie officielle, **Serveur personnalisé** une liste de serveurs que l'on tient soi-même (ajouter, modifier, supprimer, connexion directe ; HTTPS obligatoire), **Éditeur de scénario** ouvre l'[éditeur](#éditeur-de-scénario) sur le contenu d'un serveur, puis Options, Crédits et Quitter. Quand un serveur passe à une version plus récente du jeu, le menu le dit (sous Jouer, ou « version différente » dans la liste) : il suffit de télécharger la nouvelle release. En partie, le menu d'options a « Quitter vers le menu ».

## Commandes en jeu

Les touches ci-dessous sont celles par défaut : le menu d'options (Échap, ou le bouton « Options » en haut à droite) permet de changer chacune d'elles, de régler les graphismes un par un (résolution du monde, matières des surfaces, passe pixel art, nuages et fumées en volume, clarté de la nuit, ombres, distances et finesse du relief, distances des bâtiments et des arbres, détail des modèles, synchronisation verticale, plein écran), d'allumer ou d'éteindre chaque effet du rendu (nuances et relief des surfaces, matières lisses ou mates, ombres douces, occlusion ambiante, liserés de lumière, lumière à travers les feuilles, reflets sur la mer, fond de l'eau et caustiques, houle, halo des lumières, couleurs de cinéma, hautes herbes, secousses de la caméra, sang) et de régler le son (volume général, effets, ambiance, interface, alertes ; le général à zéro coupe tout). Les réglages s'appliquent tout de suite et sont gardés d'une partie à l'autre. Échap, Entrée, Maj, Alt et la souris ne se changent pas.

Sur une machine **sans carte graphique**, le processeur dessine tout (llvmpipe sous Linux) : le jeu reste jouable avec les réglages les plus légers. Dans le fichier `graphismes` (voir `XDG_CONFIG_HOME` plus bas) :

```
echelle = 50
matieres = non
pixel = non
nuages = non
fumees = non
ombres = non
relief = 3
finesse-relief = 1
relief-lointain = non
batiments = 1
detail-batiments = 0
arbres = 1
mobilier = 0
detail-modeles = 0
textures = 0
effet-bruit = non
effet-relief = non
effet-rugosite = non
effet-ombres-douces = non
effet-occlusion = non
effet-liseres = non
effet-diffusion = non
effet-reflets = non
effet-caustiques = non
effet-houle = non
effet-bloom = non
effet-aces = non
effet-herbes = non
effet-secousses = non
effet-sang = non
```

L'onglet **Interface utilisateur** des options règle chaque élément de l'écran de jeu : son échelle (50 à 200 %, en plus de l'échelle générale) et sa présence. Un panneau dont le bouton est ôté s'ouvre encore à sa touche ; les votes et l'état d'une connexion perdue se montrent toujours.

L'onglet **Accessibilité** des options vaut aussi dans l'éditeur : police OpenDyslexic dans tous les textes, daltonisme (protanopie, deutéranopie ou tritanopie : un filtre plein écran reporte les couleurs mal perçues sur celles qui le sont, interface et éditeur compris ; en plus, vue contrôle, alertes, densités et lieux en palette d'Okabe et Ito, avec hachures et formes), échelle de l'interface (80 à 150 %), contraste élevé (panneaux opaques, texte sur fond uni, contours), vitesse de la caméra au plus (clavier, molette, vols vers un territoire) et mode épilepsie (départs de coups, explosions, feux et traceurs sans éclair). Le fond du menu principal reste sous trois éclairs par seconde, mode pris ou non. Pas de lecteur d'écran.

| Commande | Effet |
|---|---|
| Flèches ou ZQSD (WASD en QWERTY), clic gauche glissé | Déplacer la caméra (sauf en Construction, un élément en main : le glisser trace une ligne) |
| Molette ou pavé tactile (deux doigts) · bouton du milieu glissé, ou Alt + clic gauche glissé | Zoomer vers le curseur (de très loin : le globe) · tourner autour du point visé, de près ; au plus bas, continuer vers le bas lève le regard vers le ciel |
| 1 à 6 | Voler vers un territoire du menu Territoires de la barre du bas (métropole, Antilles, Guyane, La Réunion, Mayotte, Saint-Pierre-et-Miquelon) |
| Clic · Maj + clic · Maj + glisser | Choisir une unité · en ajouter ou en retirer une · choisir celles du rectangle |
| Clic sur un bâtiment ou une construction | Sa fiche : ce que c'est, dans quel état, qui y est et ce qu'il y a dedans (occupants, blessés, avions, stocks) ; un chantier s'y supprime |
| Alt + clic | Ouvrir l'encyclopédie à la fiche de ce qui est sous la souris : une unité, un bâtiment ou un lieu dans le monde, une munition, une carte ou un ordre dans un panneau ; le clic ne choisit et n'ordonne rien |
| Clic droit | La sélection y va ; sur un véhicule arrêté, un aéronef posé ou un hélicoptère au treuil, les soldats choisis embarquent, et un véhicule léger s'accroche sous un hélicoptère posé qui a une élingue ; sur un chantier, les bâtisseurs choisis vont bâtir sa zone et les véhicules de fret choisis l'approvisionnent (ils y portent ce qui manque aux chantiers de la zone, du dépôt le plus proche qui l'a, jusqu'à ce que plus rien n'y manque) ; un avion se pose sur la piste la plus proche, s'il y reste un emplacement libre de son gabarit ; sur un navire qui a un pont d'envol (PHA), les hélicoptères choisis vont s'y poser et s'y ravitailler, sur un bâtiment ceux qui ont un treuil se tiennent au-dessus du toit, et sur un porte-avions les avions embarqués (Rafale M) aussi ; les engins de débarquement choisis en commencent la navette : un clic sur la grève, et ils y débarquent ses formations puis ses stocks, jusqu'à l'avoir vidé (un navire choisi, sur un engin : de même) |
| Maj + clic droit | Points de passage : un clic par point, puis relâcher Maj ; les unités au sol et les navires choisis les rejoignent l'un après l'autre. Un clic sur le premier point referme le parcours : ils y patrouillent sans fin |
| Bouton Rejoindre | Un menu donne la disposition à l'arrivée (groupée, en ligne, en colonne, en cercle, étendue), puis un clic dit où ; elle vaut ensuite pour le clic droit aussi |
| T · I · B | Tenir la position · monter, chacun dans un véhicule de sa formation · débarquer les passagers |
| Bouton Embarquer | Les places libres se lisent au-dessus de chaque véhicule, aéronef, navire ou train où l'on peut monter |
| Bouton Contenu (véhicules, aéronefs, navires, trains) | Un panneau dit qui est à bord, formation par formation, et ce qu'il porte |
| Clic sur la boussole | En vue directe, remet le nord en haut de l'écran ; son aiguille le montre |
| E | Choisir l'échelon au-dessus de la sélection : son groupe, puis sa section, sa compagnie, son régiment ; d'un membre d'un commandement (un infirmier de la compagnie), d'abord ce groupe de commandement ; une sélection qui est exactement une formation reçoit ses ordres en formation, et son chef les décompose |
| P · F (aéronefs) | Patrouiller : clic au centre, glisser pour le rayon, R alterne cercle et huit · frapper (avions qui ont des bombes) : clic sur le premier point, glisser jusqu'au dernier |
| G (artillerie, frégates) · L (avions de transport) | Mission de feu : clic au centre de la zone, glisser jusqu'au rayon, molette pour les coups par pièce (la portée des pièces est tracée) · larguer la cargaison en plateformes sous voile, ou les passagers en parachute (R passe de l'un à l'autre) : clic sur le début de l'axe, glisser dans son sens |
| C · O (véhicules de fret, avions de transport) · V (véhicules de fret) | Charger un lot d'un dépôt proche, qui reste à bord (avec Navette : cliquer aussi où le livrer, sans fin) · décharger toute la cargaison dans un dépôt ou au sol (un avion se pose à côté) · tenir ravitaillé, depuis un dépôt, le groupe d'une unité |
| Clic sur un avion armé · Frappe nucléaire… | Son panneau d'armement : ses chargements, le stock de chacun à portée (dépôt, ou soute de son navire), un clic pour en changer · un avion qui porte un ASMP-A : un clic sur la cible ouvre un vote des joueurs (F, l'axe de frappe, lui est refusé) |
| Panneau Dissuasion (en haut à gauche) · panneau des votes (en haut) | CTM, missiles des SNLE, tirs en cours ; Tirer : un clic par tête (dix pour un M51), Retour arrière ou clic droit ôte la dernière, Échap abandonne · Pour, Contre |
| Bouton Navette (avions de transport) | Navette de largage : choisir un dépôt, tout son stock ou les lots cochés, puis tracer l'axe comme pour larguer ; l'avion charge, largue, rentre et recommence jusqu'à épuisement ou un autre ordre |
| Bouton Navette (hélicoptères de transport) | Héliportage : cliquer sur le navire à vider, s'il a un pont d'envol et si les hélicoptères choisis n'y sont pas déjà tous, puis sur un point à terre ; par rotations, ils y déposent ses formations à pied, au treuil là où ils ne peuvent pas se poser, puis restent sur le pont ; celles qui ont un véhicule à bord débarquent par la mer |
| Bouton Navette (navires) | Un PHA, un ferry ou un roulier choisi : un clic sur la grève ; les engins qu'il porte se mettent à l'eau et y débarquent ses formations puis ses stocks, avec ceux qui attendent près de lui |
| C, ou boutons Charger et Fret (navires à cales) | Le fret d'un navire : le port où charger, celui où décharger, tout ou des ressources choisies, une fois ou en navette ; son panneau dit ce qu'il a dans ses cales et ce qui le retient au port |
| X (fantassins) | Décontaminer : clic au centre de la zone ; ils y ramassent les corps et les mettent en tas au centre |
| U | Sécuriser une commune : clic dedans ; la formation choisie y cherche les zombies jusqu'au dernier, chaque groupe les siens, laisse les hordes trop nombreuses pour elle, puis garde la commune |
| F1 · F2 · F3 · F4 | Affichages Commandement, Construction, Logistique, Dissuasion |
| En Construction : R, Maj + R · Alt · clic · glisser · Maj | Tourner l'élément ou le plan choisi · le poser sans l'accrocher aux voisins · poser le chantier · tracer une ligne d'éléments accrochés bout à bout (ou flanc contre flanc en travers), posée d'un seul ordre · poser au niveau du dessus (un élément qui s'empile) |
| Échap | Annuler l'ordre en cours de saisie, lâcher l'élément, ne plus suivre les unités ; quand rien n'est en cours, ouvrir ou fermer le menu d'options |
| Entrée | Discuter avec les autres joueurs, sous le pseudo choisi en rejoignant la partie (ni compte ni réservation) : Entrée envoie, Échap ferme |
| Q (A sur un clavier AZERTY) | Signaler le lieu sous le curseur à tous les joueurs, avec un mot si l'on veut : il se voit une minute, sur le relief, la carte et le globe ; un clic sur sa ligne, dans la discussion, y mène |
| F5 | Ouvrir ou fermer le journal des alertes |
| F6 | Menu Filtres : couches et catégories de lieux de la carte |
| F7 | Encyclopédie : une fiche par unité, arme, munition, construction, ressource, formation, bâtiment, lieu et ordre, avec son modèle qui tourne ; un nom précédé de « › » mène à sa fiche |
| F8 | Prévisions : la météo des deux prochains jours au centre de la vue, les marées de la côte la plus proche et la lune sur deux semaines |
| F9 | Organigramme : les formations, à terre et à bord de chaque navire ; un clic sur un nom choisit la formation entière (encore à bord, elle fera son ordre à terre), « Voir » y porte la caméra ; la sélection s'y détache ou s'y rattache |
| F10 | Menu Territoires : la caméra vole vers celui qu'on y choisit |
| F11 | Tutoriels, sur tout l'écran : un par ordre et par grand sujet, en quelques étapes filmées dans le jeu ; flèches pour tourner les pages, Espace pour arrêter le film, Échap ferme. Ils viennent du serveur, et le jeu continue derrière |
| H · F12 | Mode cinéma (interface masquée, suivi doux) · capture d'écran dans `captures/` du cache |
| W (Z en QWERTY) | Filmer le combat le plus vif : la caméra le trouve et enchaîne les plans, sans l'interface ; la même touche, Échap ou un déplacement rendent la main |
| J · K · Y · N | Caméra : suivre les unités ou le navire choisis · ajouter la vue comme point clé · jouer la trajectoire des points clés (ou l'arrêter) · l'effacer |

Sur un pavé tactile, le clic droit est le clic à deux doigts. Chaque ordre a aussi son bouton dans la barre du bas, grisé avec la raison quand il est impossible. Un clic sur une carte de la sélection fait suivre ces unités par la caméra (Maj + clic : ne garder que ce type) ; un clic sur une alerte choisit l'unité concernée (un chantier bloqué : la vue y va). Le journal des alertes garde chacune depuis l'arrivée dans la partie, avec ses heures de début et de fin, page par page ; un clic y mène aussi. L'affichage Construction liste les chantiers à moins de 2 km, les bloqués d'abord, et le total de ce qui leur manque ; au-dessus d'un chantier bloqué, un pictogramme dit pourquoi (matériaux, bâtisseurs, emprise occupée). Entassés au pied d'une construction, les zombies montent dessus : sa fiche dit combien il en faut. Les chantiers qu'un serveur refuse sont annoncés en haut de l'écran. Sur le relief, un anneau au sol repère les unités dans une scène chargée : bleu sous nos soldats et véhicules, orangé sous les zombies qui chassent ; une unité choisie a l'anneau clair de la sélection. L'interrupteur « Cercles », en bas à droite avec ceux des autres couches de la carte, les éteint (sauf celui de la sélection). Ce que désigne le curseur est cerné d'un trait plein, et le curseur dit ce que fera le clic (choisir, y aller, embarquer, bâtir, livrer, débarquer, impossible) ; tant qu'un ordre attend sa cible, les choix possibles sont cernés de pointillés. Une barre de progression suit chaque action en cours (chargement, plein, munitions, tir, soins, corps, largage, navette, chantier), sans rien choisir ; l'interrupteur « Avancement » les éteint. Là où personne n'est assez près pour voir les zombies, le terrain est terni (brouillard de guerre) : il peut y en avoir sans qu'on les voie ; l'interrupteur « Brouillard » l'éteint. Le panneau de sélection nomme la formation choisie (« 1er groupe, 2e section, 1re compagnie »), et celles que porte un navire choisi, avec son carburant, ses obus et les munitions de ses armes de bord, qui tirent seules sur les zombies à leur portée ; il montre aussi la santé des personnes choisies : moral, fatigue, faim, soif, usure et expérience moyens, et les blessés, malades et hommes en débandade. Une touche ou un clic passe l'écran d'ouverture et les textes de l'introduction ; Entrée (indiqué à l'écran) ou Échap passe toute l'introduction.

## Éditeur de scénario

L'éditeur pose des soldats, des véhicules, des formations entières (section, compagnie, régiment), des aéronefs, des navires, des constructions déjà bâties, des dépôts et des bâtiments sur la carte en 3D, avec leur cap, et écrit le fichier TOML du scénario d'un mod (`mods/<mod>/scenarios/<nom>.toml` de [beta1-server](https://github.com/labatailledefrance/beta1-server)). Au menu, **Éditeur de scénario** choisit le serveur qui donne le contenu (ce qu'on peut poser, les modèles 3D) : le serveur officiel, ou un serveur de la liste ; le client se relance alors en éditeur et demande le scénario à ouvrir (Annuler : en commencer un nouveau). En ligne de commande :

```
labatailledefrance --editeur [scenario.toml]
```

Un fichier qui n'existe pas encore part d'un scénario vide, écrit au premier enregistrement ; le fichier est réécrit sans perte (commentaires, ordre et mise en forme gardés). Pour un mod qui ajoute des types, lancer un serveur local sur ce mod (`--mods`, `--scenario`) et pointer `LBDF_SERVEUR` et `LBDF_WS` dessus. « Menu principal », dans la barre du haut, ramène au menu.

Une construction s'accroche à ses voisines comme au jeu (bout à bout, flanc contre flanc, ou dessus si elle s'empile). Elle passe en vermillon quand le serveur la refuserait au démarrage : sur l'eau ou un bâtiment, sans l'élément du dessous, sur une autre construction, ou, pour un emplacement d'avion, sans piste en dur à portée. Un avion passe en vermillon quand aucun emplacement libre de son gabarit n'est à portée (un chasseur prend aussi un emplacement gros porteur, pas l'inverse). Un navire se pose sur l'eau ; nommé, il peut porter des groupes et des formations, des aéronefs sur son pont d'envol et, s'il a un radier, des embarcations posées après lui (« À bord de », dans leurs propriétés). Ses propriétés donnent aussi son nom affiché, ses stocks en cale, sa soute d'aviation et ses colons ; surchargé, il passe en vermillon. Un aéronef a un armement et, s'il porte du fret, une cargaison. Les SNLE en patrouille, sans position, sont une liste du panneau de droite.

Une **formation** se pose d'un clic avec toutes ses subordonnées : l'éditeur montre chacun de ses membres là où le serveur le posera. Elle a un modèle, un régiment (facultatif) et peut être à bord d'un navire. « Décomposer », dans ses propriétés, la remplace par ses subordonnées directes (un régiment par ses compagnies, une compagnie par ses sections), chacune à sa place, pour les déplacer une à une ; plus rien ne les commande alors ensemble.

Un clic sur un **bâtiment du monde**, sans outil en main, dit ce qu'en sait la BD TOPO et permet de le retirer, de l'endommager au départ ou d'y mettre une poche de survivants. La palette en propose quatre à ajouter (maison, immeuble, hangar, blockhaus), dont on change ensuite les dimensions, les étages, la porte, la nature et l'usage. Le monde montre le résultat comme en partie.

Un **monument** remplace un bâtiment du monde par un modèle : cliquer sur le bâtiment, « Le remplacer par un monument », lui donner un identifiant et un modèle, puis l'ajuster (place, altitude, cap) et désigner les autres bâtiments qu'il cache. Les modèles proposés sont ceux que publie le serveur du contenu : celui d'un mod y est une fois ses assets publiés. Un monument vaut pour tous les scénarios du mod ; il s'enregistre avec le scénario, dans `monuments/<identifiant>.toml`. « Monuments du mod », dans le panneau de droite, rouvre ceux qui y sont déjà.

Les **lieux** de la palette (port, gare, hôpital, ou une catégorie qu'apporte un mod) s'ajoutent à ceux de la carte ; un lieu qui a un type sert comme les autres, une fois sa garnison sur place.

Des constructions choisies ensemble s'enregistrent en **plan de pose** (panneau de la sélection, « Plan de pose ») : le fichier `plans/<identifiant>.toml` du mod, que les joueurs trouvent dans l'onglet « Plans » de l'affichage Construction et posent d'un clic. Son nom s'écrit dans les textes du mod (`plan-<identifiant>`).

| Geste | Effet |
|---|---|
| Clic sur un type de la palette, puis sur le sol | le poser (Échap ou clic droit pour arrêter) |
| Glisser en posant une construction | poser à la chaîne : bout à bout le long de l'élément, ou flanc contre flanc en travers (les éléments en vermillon ne sont pas posés) |
| Clic sur un objet / glisser un objet | le choisir / déplacer la sélection |
| Maj+clic, Maj+glisser, Ctrl+A | ajouter ou retirer un objet de la sélection, choisir ceux d'un rectangle, tout choisir |
| R, Maj+R | tourner l'objet choisi (plusieurs : le bloc, autour de son centre), ou celui qu'on pose, d'un seizième de tour |
| Alt en posant une construction | la poser sans l'accrocher à ses voisines |
| Glisser ailleurs, molette ou pavé tactile, bouton du milieu ou Alt + glisser ailleurs, ZQSD | la caméra (déplacer, zoomer, tourner) |
| Suppr, Ctrl+D | supprimer, dupliquer la sélection |
| Ctrl+C, Ctrl+X, Ctrl+V | copier, couper la sélection ; la coller sous le curseur, disposition gardée |
| Ctrl+Z, Ctrl+Maj+Z, Ctrl+S | annuler, rétablir, enregistrer |
| Curseur « Heure » de la barre du haut | éclairer la scène à l'heure voulue (heure légale du territoire ; l'éclairage seulement) ; « Heure du serveur » reprend l'heure de la partie |

## Structure

```
src/
  main.rs, lib.rs, app.rs      point d'entrée, application Bevy (caméra, couches, commandes)
  reseau.rs, state.rs,         WebSocket et HTTP, ce que le client sait du serveur,
  donnees.rs, cache.rs, …      publications de données, cache sur disque
  fond.rs                      scène du fond du menu (GET /catalogue) : la batterie de CAESAR qui tire, un feu
  lancement.rs, serveurs.rs    menu, partie directe ou éditeur, relance (autre serveur, éditeur), adresses,
                               état d'un serveur (GET /etat), liste des serveurs personnalisés
  ouverture.rs, chargement.rs,
  introduction.rs              sources des données au lancement ; chargement, puis introduction,
                               à chaque fois qu'on rejoint un serveur
  vue.rs, globe.rs, carte.rs,
  lieux.rs, positions.rs, …    caméra, globe, carte d'état-major, lieux, unités sur la carte
  relief.rs, sol.rs, mer.rs,
  batiments.rs, arbres.rs,
  vehicules.rs, foule.rs, …    rendu du monde : terrain, bâtiments, arbres, véhicules, zombies, feu, ciel
  roues.rs, roulage.rs         roues qui tournent et braquent, assiette des véhicules sur le relief
  houle.rs                     houle de la mer, la même au processeur et au shader
  effets.rs, bloom.rs,
  reflets.rs                   effets du rendu : matières, occlusion ambiante, halo des lumières, reflets de la mer
  allegement.rs                rendu allégé : surfaces unies, monde en résolution réduite, sans prépasse
  constructions.rs,
  constructions/               chantiers, élément ou plan à poser, démontage
  apercus.rs, exemples.rs      modèles 3D de l'interface, dessinés à part ; bâtiments types
  encyclopedie.rs              fiches de l'encyclopédie, tirées du catalogue du serveur
  selection.rs, commandement.rs,
  organigramme.rs,
  discussion.rs                ce que les joueurs se disent, signaux sur la carte, pseudo
  interface/                   menu principal, sélection, ordres, bandeau, alertes et leur journal,
                               affichages Construction et Logistique, encyclopédie, menu d'options
                               et crédits,
                               accessibilité appliquée (échelle, contraste élevé)
  options.rs                   réglages du joueur : graphismes, son, touches, fichiers de préférences
  accessibilite.rs             réglages d'accessibilité, filtre et palettes pour daltoniens, éclat sans éclair
  daltonisme.rs                filtre plein écran pour daltoniens (passe après l'interface)
  editeur/                     éditeur de scénario : interface (egui), fichier du scénario réécrit
                               sans perte (toml_edit), annuler et rétablir, copier-coller,
                               monuments du mod
  shaders/                     shaders WESL, intégrés au binaire
essais/ecran/                  essai à l'écran, en CI : le client contre le vrai serveur, une capture par vue de vues.txt
```

Les modules publics de `lib.rs` contiennent la logique pure, testée par `cargo test` ; les autres la posent dans Bevy.

## Options

Une seule option en ligne de commande, `--editeur [scenario.toml]` (voir [Éditeur de scénario](#éditeur-de-scénario)) ; le reste passe par des variables d'environnement. Sans elles, il s'ouvre sur le menu principal. `LBDF_SERVEUR` et `LBDF_WS` rejoignent directement leur serveur, sans menu : ce sont aussi les seules à accepter un serveur local en clair (`http://`, `ws://`), pour les essais ; le menu, lui, n'accepte que HTTPS. Les autres variables `LBDF_*` servent aux essais.

| Variable | Rôle | Défaut |
|---|---|---|
| `LBDF_SERVEUR` | Serveur de données (`/publications.json`, tiles et assets), rejoint sans menu | menu principal, partie officielle |
| `LBDF_WS` | URL du WebSocket du serveur de jeu, rejoint sans menu ; son hôte répond aussi à `/etat` | `/ws` sur l'hôte de `LBDF_SERVEUR` |
| `LBDF_OFFICIEL` | Essais du menu : le serveur de Jouer, à la place de la partie officielle (par exemple `https://essai.exemple.fr`) | `https://srv.labatailledefrance.fr` |
| `LBDF_MENU` | Essais du menu : `serveurs` l'ouvre sur la liste des serveurs, `editeur` sur celle de l'éditeur, `jouer` rejoint dès qu'il s'affiche ; au menu, `LBDF_DEPART` remplace la vue du fond (cadrage) | accueil |
| `LBDF_PIXEL` | `0` coupe la passe pixel art | active |
| `LBDF_EFFETS` | Les seuls effets du rendu allumés, séparés par des virgules (`bruit`, `relief`, `rugosite`, `ombres-douces`, `occlusion`, `liseres`, `diffusion`, `reflets`, `caustiques`, `houle`, `bloom`, `aces`, `herbes`, `secousses`, `sang`) ; vide : aucun | ceux des options |
| `LBDF_INTRO` | `0` saute l'introduction | affichée |
| `LBDF_HEURE` | Heure UTC du ciel, en heures, côté client seulement | heure du serveur |
| `LBDF_ORAGE` | Force de l'orage au point visé, de 0 à 1, côté client seulement | celle de la météo |
| `LBDF_DEPART` | Caméra de départ : `x,y[,m/px[,inclinaison °[,cap °]]]`, x et y en km dans la projection du territoire ; sous 11,5°, le regard se lève (jusqu'à −51,6°) | celle du serveur |
| `LBDF_VOL` | Secondes : passé ce délai depuis le lancement, la caméra avance comme la touche Z tenue (chargement en mouvement, avec `LBDF_DEPART` et `LBDF_MESURE`) | absente |
| `LBDF_CAPTURE` | `fichier.png[,secondes[,nombre[,intervalle]]]` : capture d'écran après le chargement, puis sortie (`,@secondes` : depuis le lancement) ; avec `nombre`, une rafale `fichier-01.png`… espacée de `intervalle` secondes | 20 s |
| `LBDF_MESURE` | Définie : toutes les 5 s, écrit dans le journal les images par seconde, le temps CPU du monde et du rendu, le temps GPU de l'image et de chaque passe, et ce qui est dessiné (entités, maillages visibles par matériau, éléments des phases de rendu) ; coupe la synchronisation verticale. `tout` : en plus, tous les diagnostics de Bevy | absente |
| `LBDF_SHADERS` | Dossier (par exemple `src/shaders`) : remplace les shaders du jeu par ses fichiers du même nom, relus dès qu'ils changent, pour les régler sans recompiler | ceux du programme |
| `LBDF_FENETRE` | `LxH` : fenêtre de cette taille (pixels), pas agrandie, pour comparer des mesures | agrandie |
| `LBDF_AFFICHAGE` | `construction` ou `logistique` : ouvre cet affichage | Commandement |
| `LBDF_OPTIONS` | `graphismes`, `effets`, `son`, `interface`, `accessibilite` ou `touches` : ouvre le menu d'options sur cet onglet dès le lancement ; `credits` : les crédits (captures) | fermé |
| `LBDF_SELECTION`, `LBDF_REJOINDRE`, `LBDF_CHARGER`, `LBDF_RAVITAILLER` | Essais automatisés : choisir des unités en arrivant en partie et leur donner un ordre (formats dans `src/interface/mod.rs`) | aucun |
| `LBDF_ASSETS` | Dossier : lit les assets dans une sortie locale de `assets convertir` ([beta1-assets](https://github.com/labatailledefrance/beta1-assets)), sans réseau ni cache | publication du serveur |
| `XDG_CACHE_HOME`, `XDG_CONFIG_HOME` | Linux : cache, si le dossier de l'exécutable n'est pas inscriptible ; préférences (boutons des lieux et des calques, fichiers `graphismes`, `sons`, `interface`, `accessibilite` et `touches` du menu d'options, `pseudo`, liste `serveurs.json` du menu) ; tous deux sous `labatailledefrance/`. Sous Windows : `%LOCALAPPDATA%` et `%APPDATA%` | `~/.cache`, `~/.config` |
| `WGPU_ADAPTER_NAME` | Lue par Bevy : carte graphique à utiliser, par une partie de son nom (`"RTX 3060"`), utile avec deux cartes | choix de wgpu |
| `RUST_LOG` | Lue par Bevy : filtre du journal (`debug`, `beta1_client=debug`…) ; `journal.txt` s'arrête à `info` | `info` |

## Compilation

Il faut Rust, installé par [rustup](https://rustup.rs) : la version est fixée par [`rust-toolchain.toml`](rust-toolchain.toml), et `rustup toolchain install`, lancé dans le dépôt, l'installe. Sous Windows, rustup demande les outils de compilation C++ de Visual Studio (éditeur de liens MSVC). Sous Debian ou Ubuntu, il faut aussi un compilateur C, pkg-config et les en-têtes d'ALSA, que l'audio de Bevy lie à la compilation (libwayland est chargée à l'exécution, sans en-têtes) :

```
sudo apt install build-essential pkg-config libasound2-dev
cargo build --release      # binaire dans target/release/labatailledefrance
cargo run --release        # compile et ouvre le menu principal
cargo test
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo deny check   # vérifiés aussi par la CI
```

Pour jouer contre un serveur local, lancer le serveur de jeu ([beta1-server](https://github.com/labatailledefrance/beta1-server), `--listen 127.0.0.1:7425`) et un serveur HTTP qui sert `/publications.json`, une publication de tiles ([beta1-datachain](https://github.com/labatailledefrance/beta1-datachain)) et une publication d'assets ([beta1-assets](https://github.com/labatailledefrance/beta1-assets)) ; sans ces données, le client revient au menu principal, qui affiche l'erreur. Puis :

```
LBDF_SERVEUR=http://127.0.0.1:8000 LBDF_WS=ws://127.0.0.1:7425 cargo run --release
```

## Licence

[AGPL-3.0-or-later](LICENSE) ; les polices intégrées d'egui (interface de l'éditeur) gardent les leurs (OFL-1.1, Ubuntu Font Licence, MIT). Pour contribuer : [CONTRIBUTING.md](https://github.com/labatailledefrance/.github/blob/main/CONTRIBUTING.md).
